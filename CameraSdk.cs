using System;
using System.Collections.Generic;
using System.Net;
using System.Runtime.InteropServices;
using System.Linq;
using System.Text;

internal static partial class CameraInit {
    // NET_IN_MODIFY_IP.dwSize, DEVICE_NET_INFO_EX2, reserved transport fields.
    // x86 0x2df4 / 0x1ca0 from the matching IP Utility. Win64 checked in NetSDK64.cpp.
    const int InfoBytes=7328;
    [DllImport(Sdk)] static extern bool CLIENT_ModifyDeviceEx(byte[] input,byte[] output,int timeout);
    [DllImport(Sdk)] static extern bool CLIENT_QueryDevState(IntPtr session,int kind,[Out] byte[] data,int size,out int read,int timeout);
    internal static string Mask(int prefix){
        if(prefix<1||prefix>30)throw new Exception("Use máscara de /1 a /30 para endereço fixo pelo SDK.");
        return new IPAddress(BitConverter.GetBytes(IPAddress.HostToNetworkOrder(unchecked((int)(UInt32.MaxValue<<(32-prefix)))))).ToString();
    }
    static void WriteField(byte[] buf,int offset,int width,string value){
        Array.Clear(buf,offset+4,width);
        Put(buf,offset+4,width,value);
    }
    internal static void PrepareChange(byte[] buf,Request r){
        if(r.dhcp||r.address==r.previous||String.IsNullOrWhiteSpace(r.gateway))
            throw new Exception("Informe um novo IP fixo e gateway da rede selecionada.");
        Net.StaticAddress(r.address,r.prefix);
        Gateway.Validate(r.address,r.prefix,r.gateway);
        if(String.IsNullOrWhiteSpace(r.user)||String.IsNullOrEmpty(r.password)||
           Encoding.UTF8.GetByteCount(r.user)>=16||Encoding.UTF8.GetByteCount(r.password)>=16)
            throw new Exception("Esta operação do SDK aceita usuário e senha com até 15 bytes cada.");
        BitConverter.GetBytes(buf.Length).CopyTo(buf,0);
        buf[4+274]=0;
        WriteField(buf,4,64,r.address);WriteField(buf,72,64,Mask(r.prefix));WriteField(buf,136,64,r.gateway);
        WriteField(buf,764,16,r.user);WriteField(buf,780,16,r.password);
    }
    internal static object NetworkByMac(Request r,Cable link,Uri endpoint){
        bool write=r.op=="apply";
        bool plan=!write && !String.IsNullOrEmpty(r.address);
        if(plan){r.CheckDestination();Net.StaticAddress(r.address,r.prefix);Gateway.Validate(r.address,r.prefix,r.gateway);if(link.OutsideSubnet(r.address)||r.address==r.previous)throw new Exception("Destino incompatível com a rede local.");}
        if((!write&&r.op!="ports")||r.mode!="web"||r.previous!=endpoint.Host||
            MacVerification.Normalize(r.mac)==""||String.IsNullOrWhiteSpace(r.serial))
            throw new Exception("Confira endereço, MAC e série na busca local.");
        if(write&&(r.dhcp||link.OutsideSubnet(r.address)||link.IP.ToString()==r.address))
            throw new Exception("Escolha um IP fixo na rede da placa selecionada.");
        var buf=new byte[Win64?19492:11764];
        var observations=new List<Evidence>();
        var mac=MacVerification.Normalize(r.mac);
        bool taken=false;
        OpenSdk();
        try{
            Broadcast(r.local,delegate(IntPtr p,IntPtr unused){
                if(p==IntPtr.Zero||Marshal.ReadInt32(p)!=4)return;
                string ip=ReadText(p,4,64);
                if(!ValidAddress(ip))return;
                string id=MacVerification.Normalize(ReadText(p,macOffset,40));
                lock(observations){
                    if((write||plan) && ip==r.address)taken=true;
                    if(id!=mac && ip!=r.previous)return;
                    observations.Add(new Evidence{ip=ip,mac=id,serial=ReadText(p,SerialOffset,48),state=Marshal.ReadByte(p,initOffset)&3});
                    if(id==mac && ip==r.previous)Marshal.Copy(p,buf,4,InfoBytes);
                }
            });
            lock(observations){
                var e=Resolve(observations,new Input{ip=r.previous,mac=mac,serial=r.serial});
                if(e.state==1)throw new Exception("Inicialize a câmera antes de configurar a rede.");
                if(taken)throw new Exception("Outro equipamento anunciou o IP escolhido.");
            }
            string mask=Encoding.ASCII.GetString(buf,76,64).Split('\0')[0];
            string gateway=Encoding.ASCII.GetString(buf,140,64).Split('\0')[0];
            bool automatic=buf[278]!=0;
            string token;
            using(var hash=System.Security.Cryptography.SHA256.Create()){
                token="sdk:"+BitConverter.ToString(hash.ComputeHash(Encoding.UTF8.GetBytes(
                    String.Join("|",link.Id,r.local,r.previous,mac,r.serial,mask,gateway,automatic.ToString()))));
            }
            if(plan && MacVerification.Resolve(link,r.address)!="")throw new Exception("O IP de destino respondeu ao ARP.");
            if(!write)return new[]{new {token,mac,label="SDK · "+r.previous+" · "+mac,address=r.previous,
                prefix=Port.ParseMask(mask),gateway,dhcp=automatic,multiple=false}};
            if(r.token!=token)throw new Exception("Rede ou identidade mudou. Leia novamente pelo SDK.");
            PrepareChange(buf,r);
            // A previous lease can leave the verified camera's own MAC at the destination.
            // Other devices, live announcements and active ARP replies still block the change.
            if(Net.ReadArp(link.IP).Any(x=>x.IP==r.address&&MacVerification.Normalize(x.MAC)!=mac)||
               MacVerification.Resolve(link,r.address)!="")
                throw new Exception("O destino aparece no ARP. Confira o IP antes de alterar.");
            r.phase="sending";
            bool accepted=CLIENT_ModifyDeviceEx(buf,Sized(4),10000);
            return new {uncertain=!accepted,reboot=false,mac,message=accepted?"SDK aceitou a configuração. Conferindo a rede.":"Sem confirmação do SDK. Confira o MAC antes de repetir."};
        }finally{Array.Clear(buf,0,buf.Length);CLIENT_Cleanup();}
    }

    internal static string StorageStatus(byte[] data,int read,bool sd){
        if(read<4||read>data.Length)return "unsupported";
        uint count=BitConverter.ToUInt32(data,0);
        if(count==0)return sd?"no_sd":"no_disks";
        if(count>256||4+12*count>read)return "unsupported";
        if(!sd)return "disks";
        int state=data[12]&15;
        if(state==2)return "error";
        return BitConverter.ToUInt32(data,4)>0 && (state==0||state==1)?"sd_present":"sd_unknown";
    }
    internal static object StorageFallback(Request r){
        string status="unsupported";
        if(r.restartPort>0&&r.restartPort<=65535&&!String.IsNullOrEmpty(EmbeddedRoot)){
            try{
                OpenSdk();
                try{
                    var device=new byte[1024];int error;
                    var session=CLIENT_LoginEx2(r.previous,(ushort)r.restartPort,r.user,r.password,0,IntPtr.Zero,device,out error);
                    if(session!=IntPtr.Zero)try{
                        if(!String.Equals(Encoding.ASCII.GetString(device,0,48).Split('\0')[0].Trim(),r.serial.Trim(),StringComparison.OrdinalIgnoreCase))
                            throw new Exception("Identidade divergente.");
                        foreach(int kind in new[]{10,4}){
                            int read;var data=new byte[3076];
                            if(!CLIENT_QueryDevState(session,kind,data,data.Length,out read,5000))continue;
                            status=StorageStatus(data,read,kind==10);
                            if(status!="unsupported")break;
                        }
                    }finally{CLIENT_Logout(session);}
                }finally{CLIENT_Cleanup();}
            }catch{status="unsupported";}
        }
        return new {ip=r.previous,card=status};
    }
}

