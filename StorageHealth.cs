using System;
using System.Collections.Generic;
using System.IO;
using System.Net;
using System.Text;
using Map=System.Collections.Generic.Dictionary<string,object>;

// Read-only diagnostics. Keep SDK volumes in their original units for ratios only.
internal static partial class CameraInit {
    internal static object[] DecodeVolumes(byte[] data,int read,bool sd){
        if(data==null||read<4||read>data.Length)throw new InvalidDataException();
        uint count=BitConverter.ToUInt32(data,0);
        if(count>256||4+12*count>read)throw new InvalidDataException();
        var units=new object[count];
        for(int i=0;i<count;i++){
            int offset=4+i*12;
            int state=data[offset+8]&15;
            int type=data[offset+8]>>4;
            var types=new[]{"rw","ro","backup","redundant","snapshot"};
            units[i]=new {
                label=(sd?"SD":"Disco")+" "+data[offset+9]+" · partição "+data[offset+10],
                scope=data[offset+11]==0?"local":data[offset+11]==1?"remote":"unknown",
                access=type<types.Length?types[type]:"unknown",
                state=state==0?"sleep":state==1?"active":state==2?"fault":"unknown",
                total=BitConverter.ToUInt32(data,offset),
                free=BitConverter.ToUInt32(data,offset+4),bytes=false
            };
        }
        return units;
    }
    internal static object DiskReport(Request r){
        if(r.restartPort<1||r.restartPort>65535||String.IsNullOrEmpty(EmbeddedRoot))
            throw new Exception("SDK ou porta de serviço indisponível.");
        OpenSdk();
        IntPtr session=IntPtr.Zero;
        try{
            int error;
            var device=new byte[1024];
            session=CLIENT_LoginEx2(r.previous,(ushort)r.restartPort,r.user,r.password,0,IntPtr.Zero,device,out error);
            if(session==IntPtr.Zero)throw new Exception("Acesso recusado pelo SDK.");
            string sn=Encoding.ASCII.GetString(device,0,48).Split('\0')[0].Trim();
            if(!String.Equals(sn,r.serial.Trim(),StringComparison.OrdinalIgnoreCase))
                throw new Exception("Série divergente no SDK.");
            var units=new List<object>();
            bool sd=false,disks=false,partial=false;
            foreach(int kind in new[]{10,4}){
                var buf=new byte[3076];int read;
                if(!CLIENT_QueryDevState(session,kind,buf,buf.Length,out read,5000))continue;
                try{
                    units.AddRange(DecodeVolumes(buf,read,kind==10));
                    if(kind==10)sd=true;else disks=true;
                }catch(InvalidDataException){partial=true;}
            }
            return new {ip=r.previous,source="sdk",units,sd,disks,partial};
        }finally{
            try{if(session!=IntPtr.Zero)CLIENT_Logout(session);}finally{CLIENT_Cleanup();}
        }
    }
}

internal sealed partial class RpcRestart {
    static long? ByteValue(Map info,string key){
        long n;
        return Int64.TryParse(Convert.ToString(Get(info,key),Inv),System.Globalization.NumberStyles.None,Inv,out n)?(long?)n:null;
    }
    internal static object DiskSnapshot(string ip,object[] records){
        if(records==null||records.Length>256)throw new InvalidDataException();
        var units=new List<object>();
        bool partial=false;
        int index=0;
        foreach(var item in records){
            index++;
            var dev=item as Map;
            if(dev==null){partial=true;continue;}
            string name=Text(dev,"Name");
            bool sd=System.Text.RegularExpressions.Regex.IsMatch(name,@"^/dev/mmc[0-9]+$");
            string label=sd?"SD "+name.Substring(5):"Unidade "+index;
            var parts=Get(dev,"Detail") as object[];
            bool details=parts!=null&&parts.Length>0;
            if(!details)parts=new object[]{dev};
            int number=0;
            foreach(var part in parts){
                if(units.Count>=512)throw new InvalidDataException();
                number++;
                var p=part as Map;
                if(p==null){partial=true;continue;}
                string mode=Text(p,"Type");
                string access=mode=="ReadWrite"?"rw":mode=="ReadOnly"?"ro":mode=="Backup"?"backup":
                    mode=="Redundant"?"redundant":mode=="Snapshot"?"snapshot":"unknown";
                string status=Text(dev,"State");
                string state=Equals(Get(p,"IsError"),true)||Equals(Get(dev,"IsError"),true)||status=="Error"||status=="Failure"?"fault":
                    Equals(Get(p,"IsFsChecking"),true)||Equals(Get(dev,"IsFsChecking"),true)?"checking":
                    status=="Success"&&Equals(Get(p,"IsError"),false)?"active":"unknown";
                long? total=ByteValue(p,"TotalBytes"),free=ByteValue(p,"FreeBytes"),used=ByteValue(p,"UsedBytes");
                if(!free.HasValue&&total.HasValue&&used.HasValue&&used<=total)free=total-used;
                if(total.HasValue&&used.HasValue&&free.HasValue&&total-free!=used){partial=true;free=null;}
                units.Add(new {label=label+(details?" · partição "+number:""),scope=sd?"local":"unknown",access,state,total,free,bytes=true});
            }
        }
        return new {ip,source="web",units,partial};
    }
    internal static object DiskReport(Request r,IPAddress local,Uri endpoint){
        var rpc=new RpcRestart(endpoint,local);
        rpc.Login(r);
        try{
            string sn=Text(rpc.Info("magicBox.getSystemInfo"),"serialNumber");
            if(sn=="")sn=Text(rpc.Info("magicBox.getSerialNo"),"sn");
            if(!String.Equals(sn,r.serial.Trim(),StringComparison.OrdinalIgnoreCase))
                throw new Exception("Série divergente no painel.");
            object st=rpc.MediaHandle("storage.factory.instance");
            try{
                var data=rpc.MediaQuery("storage.getDeviceAllInfo",null,st);
                return DiskSnapshot(r.previous,Get(data,"info") as object[]);
            }finally{rpc.ReleaseMedia("storage.destroy",st);}
        }finally{rpc.ReleaseMedia("global.logout",null);}
    }
}
