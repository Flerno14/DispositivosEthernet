using System;
using System.IO;
using System.Net;
using System.Xml.Linq;
using System.Text;
using System.Security.Cryptography;
using System.Threading;
using System.Windows.Forms;

internal static class CameraBackup {
    internal const int Limit=16*1024*1024;
    static readonly byte[] Magic=Encoding.ASCII.GetBytes("DE-CAM-1");
    static string Folder {get{return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"DispositivosEthernet","BackupsCameras");}}
    internal static bool IsProtected(Stream s){
        s.Position=0;
        try{foreach(byte b in Magic)if(s.ReadByte()!=b)return false;return true;}
        finally{s.Position=0;}
    }
    internal static Uri Target(Uri endpoint,string value){
        Uri target;
        if(String.IsNullOrWhiteSpace(value))throw new Exception("O modelo não informou SystemBackupUri para esta conta. Verifique firmware, permissão e suporte ONVIF.");
        if(!Uri.TryCreate(value,UriKind.Absolute,out target)||target.Host!=endpoint.Host||
           (target.Scheme!="https" && (target.Scheme!="http" || endpoint.Scheme=="https"))||
           target.Fragment!="" || target.UserInfo!="" || target.IsLoopback && !endpoint.IsLoopback)
            throw new Exception("Endereço de backup recusado. Confira o IP e o protocolo da câmera.");
        return target;
    }
    static string Field(XElement identity,string key){
        string value=((string)identity.Element(Net.D+key)??"").Trim();
        if(value.Length>256 || value.IndexOfAny(new char[]{'\r','\n','\0'})>=0)throw new Exception("Identificação inválida.");
        return value;
    }
    static XElement Query(Request r,IPAddress local,Uri endpoint,string operation){
        try{return Net.Call(local,endpoint,r.user,r.password,new XElement(Net.D+operation));}
        catch(Exception e){
            if(e.Message.StartsWith("Acesso negado"))throw new Exception("Acesso negado. Confira a conta ONVIF, a permissão e o horário da câmera.");
            throw new Exception("Não foi possível consultar "+operation+". Confira conexão, permissão e suporte ONVIF do modelo.");
        }
    }
    internal static object Export(Request r,IPAddress local,Uri endpoint){
        return ExportTo(r,local,endpoint,Folder);
    }
    internal static object ExportTo(Request r,IPAddress local,Uri endpoint,string folder){
        if(r.mode!="onvif" || r.previous!=endpoint.Host || String.IsNullOrEmpty(r.password) || String.IsNullOrWhiteSpace(r.user))
            throw new Exception("Confira o endereço selecionado e a conta ONVIF.");
        if(endpoint.Scheme=="http"&&!r.allowHttp)throw new Exception("Confirme o uso de HTTP na rede confiável.");
        var device=Query(r,local,endpoint,"GetDeviceInformation");
        string serial=Field(device,"SerialNumber"),model=Field(device,"Model"),hardware=Field(device,"HardwareId"),firmware=Field(device,"FirmwareVersion");
        if(model==""||serial==""||(!String.IsNullOrWhiteSpace(r.serial)&&!String.Equals(serial,r.serial.Trim(),StringComparison.OrdinalIgnoreCase)))
            throw new Exception("Modelo ou série ausente ou divergente. Repita a busca.");
        bool review=r.op=="backup_review";
        if(!review && (r.op!="camera_backup" || serial!=r.serial || model!=r.reviewedModel || hardware!=r.reviewedHardware || firmware!=r.reviewedFirmware))
            throw new Exception("A identificação mudou. Consulte novamente antes de criar a cópia.");
        var uris=Query(r,local,endpoint,"GetSystemUris");
        var target=Target(endpoint,(string)uris.Element(Net.D+"SystemBackupUri"));
        if(review)return new {ip=endpoint.Host,model,serial,hardware,firmware,transport=target.Scheme};
        if(target.Scheme!=r.backupTransport)throw new Exception("Protocolo alterado. Revise novamente.");
        byte[] payload=Download(r,local,target);
        try{return Save(folder,model,serial,hardware,firmware,payload);}
        catch(Exception){throw new Exception("Falha ao proteger ou verificar a cópia. Confira a conta do Windows, permissões e espaço em disco.");}
        finally{Array.Clear(payload,0,payload.Length);}
    }
    static byte[] Download(Request r,IPAddress local,Uri uri){
        var req=(HttpWebRequest)WebRequest.Create(uri);
        req.Method="GET";req.Proxy=null;req.AllowAutoRedirect=false;req.KeepAlive=false;
        req.Timeout=20000;req.ReadWriteTimeout=10000;req.CachePolicy=new System.Net.Cache.RequestCachePolicy(System.Net.Cache.RequestCacheLevel.NoCacheNoStore);
        req.ServicePoint.BindIPEndPointDelegate=delegate{return new IPEndPoint(local,0);};
        var creds=new CredentialCache();var account=new NetworkCredential(r.user,r.password);
        creds.Add(uri,"Digest",account);if(uri.Scheme=="https")creds.Add(uri,"Basic",account);req.Credentials=creds;
        try{
            using(var response=(HttpWebResponse)req.GetResponse()){
                if(response.StatusCode!=HttpStatusCode.OK)throw new Exception("Download incompleto ou redirecionado. Nenhuma cópia salva.");
                using(var s=response.GetResponseStream())return ReadBinary(s,response.ContentLength,response.ContentType);
            }
        }catch(WebException e){
            using(var response=e.Response as HttpWebResponse){
                if(response!=null && ((int)response.StatusCode==401||(int)response.StatusCode==403))
                    throw new Exception("A conta não tem permissão para baixar a configuração.");
            }
            throw new Exception("Não foi possível baixar a configuração. Confira conexão, certificado e permissão.");
        }catch(IOException){throw new Exception("Download interrompido. Nenhuma cópia salva.");}
    }
    internal static byte[] ReadBinary(Stream stream,long length,string type){
        string mime=(type??"").Split(';')[0].Trim().ToLowerInvariant();
        if(mime!="application/octet-stream" && mime!="application/zip" && mime!="application/x-gzip" && mime!="application/gzip" && mime!="application/x-binary")
            throw new Exception("O modelo não retornou um formato binário aceito pelo piloto.");
        if(length>Limit || length==0)throw new Exception("Arquivo vazio ou acima de 16 MiB.");
        var watch=System.Diagnostics.Stopwatch.StartNew();
        using(var buffer=new MemoryStream()){
            byte[] chunk=new byte[32768];int n;
            while((n=stream.Read(chunk,0,chunk.Length))>0){
                if(buffer.Length+n>Limit || watch.Elapsed.TotalSeconds>35)throw new Exception("O download excedeu 16 MiB ou o tempo permitido.");
                buffer.Write(chunk,0,n);
            }
            if(buffer.Length==0 || (length>=0&&length!=buffer.Length))throw new Exception("Cópia vazia ou incompleta.");
            var head=Encoding.UTF8.GetString(buffer.GetBuffer(),0,(int)Math.Min(buffer.Length,512)).TrimStart('\uFEFF',' ','\r','\n','\t');
            if(head.StartsWith("<")||head.StartsWith("{")||head.StartsWith("["))throw new Exception("Resposta incompatível com o backup binário.");
            return buffer.ToArray();
        }
    }
    static string Hash(byte[] data){using(var h=SHA256.Create())return BitConverter.ToString(h.ComputeHash(data)).Replace("-","");}
    internal static object Save(string folder,string model,string serial,string hardware,string firmware,byte[] payload){
        if(payload.Length==0||payload.Length>Limit)throw new InvalidDataException();
        Directory.CreateDirectory(folder);
        string dest=Path.Combine(folder,"Camera-"+DateTime.Now.ToString("yyyyMMdd-HHmmss")+"-"+Guid.NewGuid().ToString("N")+".debackup");
        string tmp=dest+".part";
        try{
            using(var mem=new MemoryStream()){
                var w=new BinaryWriter(mem,Encoding.UTF8);
                foreach(string v in new[]{model,serial,hardware,firmware,DateTime.UtcNow.ToString("o"),Hash(payload)})w.Write(v);
                w.Write(payload.Length);w.Write(payload);w.Flush();
                var raw=mem.ToArray();
                try{
                    var sealedBytes=ProtectedData.Protect(raw,Magic,DataProtectionScope.CurrentUser);
                    using(var file=new FileStream(tmp,FileMode.CreateNew,FileAccess.Write,FileShare.None)){
                        file.Write(Magic,0,Magic.Length);file.Write(sealedBytes,0,sealedBytes.Length);file.Flush(true);
                    }
                }finally{Array.Clear(raw,0,raw.Length);}
            }
            var receipt=Verify(tmp,dest,Hash(payload));
            File.Move(tmp,dest);return receipt;
        }finally{if(File.Exists(tmp))File.Delete(tmp);}
    }
    internal static object Verify(string path,string display,string expected){
        byte[] blob;
        using(var f=new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.Read)){
            if(f.Length>Limit+65536||!IsProtected(f))throw new InvalidDataException();
            f.Position=Magic.Length;blob=new BinaryReader(f).ReadBytes((int)f.Length-Magic.Length);
        }
        byte[] raw=ProtectedData.Unprotect(blob,Magic,DataProtectionScope.CurrentUser);
        try{
            using(var reader=new BinaryReader(new MemoryStream(raw))){
                string model=reader.ReadString(),serial=reader.ReadString(),hardware=reader.ReadString(),firmware=reader.ReadString(),created=reader.ReadString(),sha256=reader.ReadString();
                int size=reader.ReadInt32();
                if(size<1||size>Limit||reader.BaseStream.Length-reader.BaseStream.Position!=size||
                    (expected!=null&&expected!=sha256)||Hash(reader.ReadBytes(size))!=sha256)throw new InvalidDataException();
                return new {file=display,model,serial,hardware,firmware,created,sha256,size};
            }
        }finally{Array.Clear(raw,0,raw.Length);}
    }
    internal static object Inspect(){
        string path=null;bool failed=false;
        var t=new Thread(delegate(){
            try{using(var dialog=new OpenFileDialog{Title="Verificar cópia protegida",Filter="Backup da câmera (*.debackup)|*.debackup",InitialDirectory=Folder,RestoreDirectory=true}){
                if(dialog.ShowDialog()==DialogResult.OK)path=dialog.FileName;
            }}catch{failed=true;}
        });
        t.SetApartmentState(ApartmentState.STA);t.Start();t.Join();
        if(failed)throw new Exception("Não foi possível abrir o seletor de arquivos.");
        if(path==null)return new {cancelled=true};
        try{return Verify(path,path,null);}catch{throw new Exception("Cópia inválida, alterada ou inacessível com a conta atual do Windows.");}
    }
}
