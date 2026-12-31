using System;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading;

class BackupPilot {
    static void ExpectFailure(Action a){
        try{a();}catch{return;}
        throw new Exception("Expected rejection");
    }
    static void Require(bool ok){if(!ok)throw new Exception("Assertion failed");}
    static readonly byte[] payload=Encoding.ASCII.GetBytes("BIN-TEST-ONLY-1234567890");
    static void Main(){
        var root=Path.Combine(Path.GetTempPath(),"backup-pilot-"+Guid.NewGuid().ToString("N"));
        var server=new TcpListener(IPAddress.Loopback,0);server.Start();
        Uri endpoint=new Uri("http://127.0.0.1:"+((IPEndPoint)server.LocalEndpoint).Port+"/onvif/device_service");
        var url=new Uri(endpoint,"/config.bin");
        ExpectFailure(()=>CameraBackup.Target(endpoint,"http://192.0.2.2/other"));
        ExpectFailure(()=>CameraBackup.Target(endpoint,null));
        ExpectFailure(()=>CameraBackup.Target(new Uri("https://127.0.0.1/"),url.AbsoluteUri));
        ExpectFailure(()=>CameraBackup.Target(endpoint,"http://test@127.0.0.1/"));
        ExpectFailure(()=>CameraBackup.ReadBinary(new MemoryStream(payload),payload.Length,"text/html"));
        ExpectFailure(()=>CameraBackup.ReadBinary(new MemoryStream(payload),payload.Length+1,"application/octet-stream"));
        ExpectFailure(()=>CameraBackup.ReadBinary(new MemoryStream(payload),CameraBackup.Limit+1,"application/octet-stream"));
        ExpectFailure(()=>CameraBackup.ReadBinary(new MemoryStream(Encoding.ASCII.GetBytes("<html>")),6,"application/octet-stream"));
        // Native CGI exports may contain bytes outside UTF-8. Never reserialize the backup.
        var cfg=Encoding.ASCII.GetBytes("{\"General\":{},\"Network\":{},\"Encode\":[],\"label\":\""+new string('A',1100)+"\"}");
        cfg[cfg.Length-4]=0xe7;
        var accepted=CameraBackup.ReadBinary(new MemoryStream(cfg),cfg.Length,"application/octet-stream",true);
        Require(Convert.ToBase64String(accepted)==Convert.ToBase64String(cfg));
        ExpectFailure(()=>CameraBackup.ReadBinary(new MemoryStream(cfg),cfg.Length,"application/octet-stream"));
        var denied=Encoding.ASCII.GetBytes("{\"error\":true,\"General\":{},\"Network\":{},\"Encode\":[],\"label\":\""+new string('A',1100)+"\"}");
        ExpectFailure(()=>CameraBackup.ReadBinary(new MemoryStream(denied),denied.Length,"application/octet-stream",true));
        ExpectFailure(()=>CameraBackup.ReadBinary(new MemoryStream(cfg,0,cfg.Length-1),cfg.Length-1,"application/octet-stream",true));
        var req=new Request{op="backup_review",mode="onvif",user="tester",password="demo",previous=endpoint.Host};
        ExpectFailure(()=>CameraBackup.ExportTo(req,IPAddress.Loopback,endpoint,root));
        req.allowHttp=true;
        Exception failure=null;
        var thread=new Thread(delegate(){
            try{
                foreach(string op in new[]{"GetDeviceInformation","GetSystemUris","GetDeviceInformation","GetSystemUris","GET","GetDeviceInformation","GetDeviceInformation","GetSystemUris","DENY"}){
                    using(var client=server.AcceptTcpClient())using(var s=client.GetStream()){
                        s.ReadTimeout=5000;
                        var input=new StreamReader(s,Encoding.ASCII);
                        string line=input.ReadLine();int length=0;
                        bool binary=op=="GET"||op=="DENY";
                        Require(line.StartsWith(binary?"GET /config.bin ":"POST /onvif/device_service "));
                        while(!String.IsNullOrEmpty(line=input.ReadLine())){
                            if(line.StartsWith("Content-Length:",StringComparison.OrdinalIgnoreCase))length=int.Parse(line.Split(':')[1]);
                            if(line.StartsWith("Expect:",StringComparison.OrdinalIgnoreCase)){var ack=Encoding.ASCII.GetBytes("HTTP/1.1 100 Continue\r\n\r\n");s.Write(ack,0,ack.Length);}
                        }
                        char[] body=new char[length];Require(input.ReadBlock(body,0,length)==length);
                        if(!binary)Require(new string(body).Contains(op));
                        string fields=op=="GetDeviceInformation"?"<Model>TEST</Model><SerialNumber>SN1</SerialNumber><HardwareId>A</HardwareId><FirmwareVersion>V1</FirmwareVersion>":"<SystemBackupUri>"+url.AbsoluteUri+"</SystemBackupUri>";
                        byte[] data=binary?payload:Encoding.ASCII.GetBytes("<s:Envelope xmlns:s='http://www.w3.org/2003/05/soap-envelope'><s:Body><"+op+"Response xmlns='http://www.onvif.org/ver10/device/wsdl'>"+fields+"</"+op+"Response></s:Body></s:Envelope>");
                        var header=Encoding.ASCII.GetBytes("HTTP/1.1 "+(op=="DENY"?"403 Forbidden":"200 OK")+"\r\nConnection: close\r\nContent-Type: "+(binary?"application/octet-stream":"application/soap+xml")+"\r\nContent-Length: "+data.Length+"\r\n\r\n");
                        s.Write(header,0,header.Length);s.Write(data,0,data.Length);
                    }
                }
            }catch(Exception e){failure=e;}
        });thread.IsBackground=true;thread.Start();
        try{
            CameraBackup.ExportTo(req,IPAddress.Loopback,endpoint,root);Require(!Directory.Exists(root));
            req.op="camera_backup";req.reviewedModel="TEST";req.reviewedHardware="A";req.reviewedFirmware="V1";req.serial="SN1";req.backupTransport="http";
            CameraBackup.ExportTo(req,IPAddress.Loopback,endpoint,root);
            req.reviewedFirmware="V2";ExpectFailure(()=>CameraBackup.ExportTo(req,IPAddress.Loopback,endpoint,root));
            req.reviewedFirmware="V1";ExpectFailure(()=>CameraBackup.ExportTo(req,IPAddress.Loopback,endpoint,root));
            Require(thread.Join(3000));if(failure!=null)throw failure;
            var files=Directory.GetFiles(root);Require(files.Length==1);string file=files[0];
            CameraBackup.Verify(file,file,null);ExpectFailure(()=>Maintenance.Review(file));
            var protectedBytes=File.ReadAllBytes(file);
            Require(!Encoding.ASCII.GetString(protectedBytes).Contains("BIN-TEST"));
            protectedBytes[protectedBytes.Length-1]^=1;File.WriteAllBytes(file,protectedBytes);
            ExpectFailure(()=>CameraBackup.Verify(file,file,null));

            var serializer=new System.Web.Script.Serialization.JavaScriptSerializer();
            Func<string,string> list=after=>serializer.Serialize(CameraBackup.ListCopies(root,after));
            Require(list(null).Contains("\"receipt\":null"));
            for(int i=0;i<24;i++)CameraBackup.Save(root,"TEST","SN1","A","V1",payload,"SDK");
            var page=serializer.Deserialize<System.Collections.Generic.Dictionary<string,object>>(list(null));
            string cursor=(string)page["next"];Require(!String.IsNullOrEmpty(cursor));
            Require(list(null).Contains("SN1")&&!list(null).Contains("BIN-TEST"));
            Require(list(cursor).Contains("\"next\":\"\""));
            ExpectFailure(()=>CameraBackup.ListCopies(root,"../external.debackup"));
            foreach(string entry in Directory.GetFiles(root))File.Delete(entry);
            Directory.Delete(root);Require(list(null).Contains("\"rows\":[]"));
            Console.WriteLine("OK "+(IntPtr.Size*8)+" bits: ONVIF, 403, identity change, limits, DPAPI, corruption, upload guard.");
        }finally{server.Stop();}
    }
}
