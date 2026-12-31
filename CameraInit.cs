using System;
using System.IO;
using System.Collections.Generic;
using System.Linq;
using System.Net;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;

// Each architecture uses its own verified SDK in the application's network process.
internal static partial class CameraInit {
    const string Sdk = "dhnetsdk.dll";
    [DllImport("kernel32", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern IntPtr LoadLibraryEx(string file, IntPtr reserved, uint flags);
    [DllImport(Sdk)] static extern bool CLIENT_Init(IntPtr callback, IntPtr context);
    [DllImport(Sdk)] static extern void CLIENT_Cleanup();
    [DllImport(Sdk)] static extern uint CLIENT_GetLastError();
    [UnmanagedFunctionPointer(CallingConvention.StdCall)]
    delegate void Found(IntPtr device, IntPtr context);
    [DllImport(Sdk)] static extern bool CLIENT_SearchDevicesByIPs(byte[] query, Found found, IntPtr context, string local, int timeout);
    [DllImport(Sdk)] static extern bool CLIENT_InitDevAccount(byte[] input, byte[] output, int timeout, string local);

    public sealed class Input { public string local, ip, mac, password, email, serial; public bool outside; public Action sending; }
    static void Put(byte[] buffer, int offset, int capacity, string text) {
        byte[] bytes = Encoding.UTF8.GetBytes(text ?? "");
        if (bytes.Length >= capacity || (text ?? "").IndexOf('\0') >= 0)
            throw new Exception("Um dos campos excede o tamanho aceito pelo SDK.");
        bytes.CopyTo(buffer, offset);
    }
    static byte[] Sized(int length) {
        var data = new byte[length];
        BitConverter.GetBytes(length).CopyTo(data,0);
        return data;
    }
    static string ReadText(IntPtr device, int offset, int size) {
        return Marshal.PtrToStringAnsi(IntPtr.Add(device,offset),size).Split('\0')[0];
    }
    static string NormalMac(string value) {return value.Replace(":", "-").ToUpperInvariant();}
    // Prefer the machine installation. Never load an unverified binary.
    internal static IEnumerable<string> Roots() {
        foreach(var folder in new[]{Environment.SpecialFolder.ProgramFilesX86,Environment.SpecialFolder.UserProfile}){
            var root=Environment.GetFolderPath(folder);
            if(!String.IsNullOrEmpty(root))yield return Path.Combine(root,"IP Utility");
        }
    }
    internal static void WithVerifiedFile(IEnumerable<string> roots,string name,Action<string> use,params string[] accepted) {
        foreach(string root in roots){
            string file=Path.Combine(root,name);
            FileStream stream;
            try {stream=File.OpenRead(file);}
            catch(IOException){continue;}
            catch(UnauthorizedAccessException){continue;}
            using(stream) using(var hash=SHA256.Create()){
                if(!accepted.Contains(BitConverter.ToString(hash.ComputeHash(stream)).Replace("-","")))continue;
                use(file);
                return;
            }
        }
        throw new Exception(name==Sdk?"Falha na integridade do SDK incorporado.": "IP Utility Next: "+name+" ausente, inacessível ou de versão não validada.");
    }
    static readonly string[] UtilityHashes={"677A68715BEBF1FE9D679C7103EE513D08D806F939E81E9B496BD58AB4A32B36","19BA71C31BF90C69BC9322E5E9FA2E3D220C0E0498E234AC157DDE9D63C14EB1"};
    internal static object Inspect(IEnumerable<string> roots,string name,params string[] hashes){
        string version="";bool ok=false;
        try{
            WithVerifiedFile(roots,name,path=>{
                ok=true;
                version=System.Diagnostics.FileVersionInfo.GetVersionInfo(path).FileVersion??"";
            },hashes);
        }catch(Exception){}
        bool found=roots.Any(root=>File.Exists(Path.Combine(root,name)));
        return new {ok,version,state=ok?"SHA-256 validado":found?"Não validado ou inacessível":"Não localizado"};
    }
    [DllImport("kernel32", ExactSpelling=true, CharSet=CharSet.Ansi)]
    static extern IntPtr GetProcAddress(IntPtr module, string name);
    static bool Win64 {get{return IntPtr.Size==8;}}
    static string ExpectedHash {get{return Win64?"E5463ED074E8094C2E6A5F2D048E005CE3FF505B3432A746EE645FE556DD3A6E":SdkHash;}}
    internal static string EmbeddedRoot;
    static IEnumerable<string> SdkRoots(){
        if(String.IsNullOrEmpty(EmbeddedRoot))return new string[0];
        return new[]{EmbeddedRoot};
    }
    // Both account layouts use 480 bytes. Query includes a trailing callback on Win64.
    // tests/NetSDK64.cpp checks this against the matching vendor header.
    static int QuerySize {get{return Win64?16400:16392;}}
    static int AccountSize {get{return 480;}}
    static bool CheckSdk(){
        try {
            LoadSdk();
            return library!=IntPtr.Zero && new[]{"CLIENT_Init","CLIENT_Cleanup","CLIENT_GetLastError","CLIENT_SearchDevicesByIPs","CLIENT_InitDevAccount"}
                .All(name=>GetProcAddress(library,name)!=IntPtr.Zero);
        }catch(Exception){return false;}
    }
    internal static object Diagnostics(){
        return new {sdkLoaded=CheckSdk(),bits=IntPtr.Size*8,framework=Environment.Version.ToString(),
            sdk=Inspect(SdkRoots(),Sdk,ExpectedHash),utility=Inspect(Roots(),"IP Utility.exe",UtilityHashes)};
    }
    internal static void Wizard(){
        WithVerifiedFile(Roots(),"IP Utility.exe",path=>{
            System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo(path){WorkingDirectory=Path.GetDirectoryName(path),UseShellExecute=true});
        },UtilityHashes);
    }
    internal const string SdkHash="5875E81E9ED250AE50E31DF06B50855607C6BBDF99F51E8C343C53B90677AB80";
    // DEVICE_NET_INFO_EX, x86 SDK validated above. Both operations use the same field.
    const int macOffset=4+64+4+64+64;
    const int initOffset=macOffset+40+32+4+88+48+128+32+128+64+16+16+12+4+64;
    static IntPtr library;
    static void LoadSdk() {

        if(library==IntPtr.Zero){
            WithVerifiedFile(SdkRoots(),Sdk,dll=>library=LoadLibraryEx(dll,IntPtr.Zero,0x100|0x800),ExpectedHash);
        }
    }
    static void OpenSdk(){
        LoadSdk();
        if(library==IntPtr.Zero || !CLIENT_Init(IntPtr.Zero,IntPtr.Zero))
            throw new Exception("Falha ao iniciar o SDK de "+(IntPtr.Size*8)+" bits.");
    }
    [DllImport(Sdk,CharSet=CharSet.Ansi,ExactSpelling=true)]
    static extern IntPtr CLIENT_LoginEx2(string ip,ushort port,string user,string password,int mode,IntPtr extra,[Out] byte[] device,out int error);
    [DllImport(Sdk)] static extern bool CLIENT_Logout(IntPtr session);
    [DllImport(Sdk)] static extern bool CLIENT_ExportConfigFileJson(IntPtr session,[Out] byte[] buffer,int capacity,out int length,IntPtr extra,int wait);
    [DllImport(Sdk)] static extern bool CLIENT_RebootDev(IntPtr session);

    internal static bool SameCamera(Device d, Request r) {
        string sn;
        return d!=null && d.IP==r.previous && MacVerification.Normalize(r.mac)!="" &&
            MacVerification.Normalize(d.MAC)==MacVerification.Normalize(r.mac) &&
            d.Info.TryGetValue("serial",out sn) && !String.IsNullOrWhiteSpace(sn) &&
            String.Equals(sn.Trim(),r.serial,StringComparison.OrdinalIgnoreCase);
    }
    static Device FindCamera(Request r) {
        var devices=Search(r.local,new[]{r.previous}).Devices;
        if(devices.Any(x=>x.IP==r.previous && MacVerification.Normalize(x.MAC)!="" && MacVerification.Normalize(x.MAC)!=MacVerification.Normalize(r.mac)))
            throw new Exception("MAC divergente. Confira o endereço antes de continuar.");
        return MacVerification.Match(devices,r.mac,r.previous);
    }
    internal static object SendRestart(Request r, string authenticated, Func<bool> send, Func<uint> lastError) {
        if(r.op!="reboot" || r.phase!="before_send" || String.IsNullOrWhiteSpace(authenticated) ||
           !String.Equals(authenticated,r.serial,StringComparison.OrdinalIgnoreCase))
            throw new Exception("Série divergente ou pedido já enviado. Operação interrompida.");
        r.phase="sending";
        if(!send())throw new Exception("Reinício SDK sem confirmação. Código "+lastError().ToString("X8")+". Não repita o pedido.");
        r.phase="readback";
        return new {message="Pedido aceito pelo SDK Intelbras/Dahua. Aguardando retorno."};
    }
    internal static object Restart(Request r,Uri endpoint) {
        bool review=r.op=="maintenance_identity" && r.rebootReview;
        if((!review && r.op!="reboot") || r.rpcRestart || r.mode!="web" || r.previous!=endpoint.Host ||
            MacVerification.Normalize(r.mac)=="" || r.user.Contains("\0") || r.password.Contains("\0") ||
            Encoding.UTF8.GetByteCount(r.user)>=64 || Encoding.UTF8.GetByteCount(r.password)>=64)
            throw new Exception("Confira IP, MAC e credenciais do SDK.");
        var d=FindCamera(r);
        string sn,portText,firmware;
        int port;
        if(d==null || !d.Info.TryGetValue("serial",out sn) || String.IsNullOrWhiteSpace(sn) ||
           !d.Info.TryGetValue("port",out portText) || !Int32.TryParse(portText,out port) || port<1 || port>65535)
            throw new Exception("SDK não confirmou MAC, série e porta de serviço. Repita a descoberta.");
        if(review && String.IsNullOrWhiteSpace(r.serial))r.serial=sn.Trim();
        if(!SameCamera(d,r) || (!review && r.restartPort!=port))
            throw new Exception("Identidade ou porta alterada. Revise novamente a câmera.");
        d.Info.TryGetValue("firmware",out firmware);
        OpenSdk();
        try{
            var device=new byte[1024]; int error;
            var handle=CLIENT_LoginEx2(r.previous,(ushort)port,r.user,r.password,0,IntPtr.Zero,device,out error);
            if(handle==IntPtr.Zero)throw new Exception("Acesso SDK recusado na porta "+port+". Código "+error+".");
            try{
                string authenticated=Encoding.ASCII.GetString(device,0,48).Split('\0')[0].Trim();
                if(!String.Equals(authenticated,r.serial,StringComparison.OrdinalIgnoreCase))
                    throw new Exception("Série do login SDK divergente. Pedido bloqueado.");
                if(review)return new {ip=d.IP,serial=authenticated,model=d.Model,firmware,port,mac=d.MAC};
                return SendRestart(r,authenticated,()=>CLIENT_RebootDev(handle),()=>unchecked((uint)CLIENT_GetLastError()));
            }finally{CLIENT_Logout(handle);}
        }finally{CLIENT_Cleanup();}
    }

    static bool Probe(Request r,int port,bool rtsp) {
        if(port<1||port>65535)return false;
        try{
            using(var tcp=new System.Net.Sockets.TcpClient(new IPEndPoint(IPAddress.Parse(r.local),0))){
                if(!tcp.ConnectAsync(IPAddress.Parse(r.previous),port).Wait(1200) || !tcp.Connected)return false;
                if(!rtsp)return true;
                var stream=tcp.GetStream();
                stream.ReadTimeout=stream.WriteTimeout=1200;
                var req=Encoding.ASCII.GetBytes("OPTIONS rtsp://"+r.previous+":"+port+"/ RTSP/1.0\r\nCSeq: 1\r\n\r\n");
                stream.Write(req,0,req.Length);
                var buf=new byte[13]; int n=0;
                while(n<buf.Length){int size=stream.Read(buf,n,buf.Length-n);if(size==0)return false;n+=size;}
                string status=Encoding.ASCII.GetString(buf);
                return status=="RTSP/1.0 200 " || status=="RTSP/1.0 401 ";
            }
        }catch(Exception){return false;}
    }
    // Single manual check. No login, SDK session or network changes.
    internal static object Connectivity(Request r,Cable link,Uri endpoint){
        long? pingMs=null;
        bool? ping=null;
        try{
            using(var p=new System.Net.NetworkInformation.Ping()){
                var reply=p.Send(IPAddress.Parse(r.previous),700);
                ping=reply.Status==System.Net.NetworkInformation.IPStatus.Success;
                if(ping==true)pingMs=reply.RoundtripTime;
            }
        }catch(System.Net.NetworkInformation.PingException){}
        var web=MacVerification.PanelResponds(link,new Uri(endpoint.GetLeftPart(UriPartial.Authority)+"/"));
        bool? rtsp=null,service=null;
        if(r.rtspPort>0)rtsp=Probe(r,r.rtspPort,true);
        if(r.restartPort>0)service=Probe(r,r.restartPort,false);
        return new {ip=r.previous,local=r.local,ping,pingMs,web,rtsp,service};
    }
    internal static object ReturnStatus(Request r,Cable link,Uri endpoint) {
        bool online=MacVerification.PanelResponds(link,new Uri(endpoint.GetLeftPart(UriPartial.Authority)+"/"));
        bool rtsp=Probe(r,r.rtspPort,true);
        bool identity=false, mismatch=false;
        int port=r.restartPort;
        if((online || r.storageSdk) && r.checkIdentity){
            var d=FindCamera(r);
            string value;
            identity=SameCamera(d,r);
            if(d!=null && d.Info.TryGetValue("serial",out value) && !String.IsNullOrWhiteSpace(value) && !identity)mismatch=true;
            int actual;
            if(identity && d.Info.TryGetValue("port",out value) && Int32.TryParse(value,out actual))port=actual;
        }
        bool sdk=Probe(r,port,false);
        bool? ping=null;
        try{using(var p=new System.Net.NetworkInformation.Ping())ping=p.Send(IPAddress.Parse(r.previous),500).Status==System.Net.NetworkInformation.IPStatus.Success;}catch{}
        return new {ip=r.previous,online,rtsp,sdk,identity,mismatch,port,ping};
    }
    internal static byte[] ExportSettings(Request r,string serial){
        if(r.backupPort<1||r.backupPort>65535||r.user.Contains("\0")||r.password.Contains("\0")||
           Encoding.UTF8.GetByteCount(r.user)>=64||Encoding.UTF8.GetByteCount(r.password)>=64)
            throw new Exception("Confira porta de serviço e tamanho da conta SDK.");
        OpenSdk();
        IntPtr session=IntPtr.Zero;
        try{
            // NET_DEVICEINFO_Ex starts with sSerialNumber[DH_SERIALNO_LEN].
            var device=new byte[1024];int error;
            session=CLIENT_LoginEx2(r.previous,(ushort)r.backupPort,r.user,r.password,0,IntPtr.Zero,device,out error);
            if(session==IntPtr.Zero)throw new Exception("O SDK não confirmou o acesso. Confira conta e porta de serviço. Código "+error+".");
            try{
                var sn=Encoding.ASCII.GetString(device,0,48).Split('\0')[0].Trim();
                if(!String.Equals(sn,serial,StringComparison.OrdinalIgnoreCase))throw new Exception("A série lida pelo SDK diverge do painel. Exportação cancelada.");
                var buffer=new byte[CameraBackup.Limit];
                try{
                    int size;
                    if(!CLIENT_ExportConfigFileJson(session,buffer,buffer.Length,out size,IntPtr.Zero,25000))
                        throw new Exception("O SDK não exportou a configuração. Confira suporte e permissão. Código "+CLIENT_GetLastError().ToString("X8")+".");
                    if(size<32||size>=buffer.Length)throw new Exception("Tamanho inválido ou limite de 16 MiB atingido pelo SDK.");
                    var result=new byte[size];Buffer.BlockCopy(buffer,0,result,0,size);return result;
                }finally{Array.Clear(buffer,0,buffer.Length);}
            }finally{CLIENT_Logout(session);}
        }finally{CLIENT_Cleanup();}
    }
    [UnmanagedFunctionPointer(CallingConvention.StdCall)]
    delegate void FoundEx(IntPtr handle, IntPtr device, IntPtr context);
    [DllImport(Sdk)] static extern IntPtr CLIENT_StartSearchDevicesEx(byte[] input,byte[] output);
    [DllImport(Sdk)] static extern bool CLIENT_StopSearchDevices(IntPtr handle);

    // DEVICE_NET_INFO_EX2 starts with DEVICE_NET_INFO_EX. Preserve the SDK's MAC spelling.
    static void Broadcast(string local,Found collect){
        FoundEx callback=delegate(IntPtr handle,IntPtr p,IntPtr user){collect(p,user);};
        byte[] input=Sized(Win64?112:88);
        Put(input,4,64,local);
        int offset=Win64?72:68;
        var ptr=Marshal.GetFunctionPointerForDelegate(callback);
        if(Win64)BitConverter.GetBytes(ptr.ToInt64()).CopyTo(input,offset);
        else BitConverter.GetBytes(ptr.ToInt32()).CopyTo(input,offset);
        var search=CLIENT_StartSearchDevicesEx(input,Sized(4));
        if(search==IntPtr.Zero)throw new Exception("Não foi possível iniciar a descoberta local do SDK.");
        try{System.Threading.Thread.Sleep(3200);}
        finally{CLIENT_StopSearchDevices(search);GC.KeepAlive(callback);}
    }
    internal sealed class Evidence {
        public string mac,serial,ip;
        public int state, reset;
    }
    internal static bool ValidAddress(string ip){
        IPAddress v;
        return IPAddress.TryParse(ip,out v)&&v.AddressFamily==System.Net.Sockets.AddressFamily.InterNetwork&&
            v.ToString()==ip&&v.GetAddressBytes()[0]>0&&v.GetAddressBytes()[0]<224&&v.GetAddressBytes()[0]!=127;
    }
    internal static Evidence Resolve(List<Evidence> observed, Input r) {
        var same=observed.Where(x=>NormalMac(x.mac)==NormalMac(r.mac)).ToArray();
        if(same.Length==0) throw new Exception("O SDK não confirmou o MAC nesta interface. Repita a busca local.");
        if(same.Any(x=>x.ip!=r.ip))throw new Exception("O IP do MAC mudou. Atualize a busca local e confira o favorito.");
        if(observed.Any(x=>x.ip==r.ip && NormalMac(x.mac)!=NormalMac(r.mac)))
            throw new Exception("Conflito de IP na descoberta do SDK. Isole a câmera antes de inicializar.");
        var e=same[0];
        if(same.Any(x=>x.serial!=e.serial || x.state!=e.state || x.reset!=e.reset) ||
           (!String.IsNullOrWhiteSpace(r.serial)&&!String.Equals(e.serial,r.serial.Trim(),StringComparison.OrdinalIgnoreCase)))
            throw new Exception("Série ou estado divergente na descoberta do SDK. Atualize a busca.");
        return e;
    }
    static Evidence ProbeActivation(Input r,bool broadcast){
        var observed=new List<Evidence>();
        Found found=delegate(IntPtr p,IntPtr ctx){
            if(p==IntPtr.Zero)return;
            var item=new Evidence{ip=ReadText(p,4,64),mac=ReadText(p,macOffset,40),serial=ReadText(p,SerialOffset,48),
                state=Marshal.ReadByte(p,initOffset)&3,reset=Marshal.ReadByte(p,initOffset+1)};
            if(!ValidAddress(item.ip))return;
            lock(observed)observed.Add(item);
        };
        if(broadcast)Broadcast(r.local,found);
        else{
            var query=Sized(QuerySize);
            BitConverter.GetBytes(1).CopyTo(query,4);Put(query,8,64,r.ip);
            CLIENT_SearchDevicesByIPs(query,found,IntPtr.Zero,r.local,4000);
        }
        GC.KeepAlive(found);
        lock(observed)return Resolve(observed,r);
    }
    internal static void Activate(Input r) {
        OpenSdk();
        try {
            var e=ProbeActivation(r,r.outside);
            if(e.state!=1) throw new Exception(e.state==2?"Esta câmera já foi inicializada.":"A câmera não anunciou suporte à inicialização.");
            r.serial=e.serial;
            var input=Sized(AccountSize);
            try {
                Put(input,4,40,e.mac);
                Put(input,44,128,"admin");
                Put(input,172,128,r.password);
                if(!string.IsNullOrEmpty(r.email)) {
                    if((e.reset&2)==0) throw new Exception("Este modelo não anunciou recuperação por e-mail.");
                    Put(input,332,64,r.email);
                }
                input[397]=(byte)e.reset;
                if(r.sending!=null)r.sending();
                bool accepted=CLIENT_InitDevAccount(input,Sized(4),7000,r.local);
                uint code=accepted?0:CLIENT_GetLastError();
                System.Threading.Thread.Sleep(1200);
                Evidence after;
                try{after=ProbeActivation(r,r.outside);}
                catch{throw new Exception("Envio realizado, retorno não confirmado. Repita a busca local antes de tentar novamente.");}
                if(!accepted && after.state==2)throw new Exception("Câmera inicializada, mas o SDK não confirmou a senha. Confira o acesso antes de continuar.");
                if(after.state!=2)throw new Exception(accepted?"SDK aceitou o pedido, mas a inicialização ainda não foi confirmada. Atualize a busca.":
                    "Inicialização não confirmada (SDK 0x"+code.ToString("X8")+"). Confira senha, recuperação e estado na busca local.");
            } finally { Array.Clear(input,0,input.Length); }
        } finally { CLIENT_Cleanup(); }
    }
    // Offsets in DEVICE_NET_INFO_EX for both verified SDKs.
    const int SerialOffset=364, FirmwareOffset=412, DetailOffset=540, HttpPortOffset=796, ExtendedDetailOffset=879;
    internal static DiscoveryResult Search(string local,string[] targets,bool includeLocal=false) {
        if(targets==null || (targets.Length==0&&!includeLocal) || targets.Length>1024)throw new Exception("Faixa inválida para o SDK.");
        var records=new Dictionary<string,Device>();
        var warnings=new List<string>();
        OpenSdk();
        try {
            Action<IntPtr,HashSet<string>> collect=delegate(IntPtr p,HashSet<string> allowed){
                    if(p==IntPtr.Zero)return;
                    string ip=ReadText(p,4,64);
                    if(allowed!=null&&!allowed.Contains(ip))return;
                    if(!ValidAddress(ip))return;
                    string kind=ReadText(p,240,32);
                    string model=ReadText(p,ExtendedDetailOffset,64);
                    if(string.IsNullOrWhiteSpace(model))model=ReadText(p,DetailOffset,32);
                    if(string.IsNullOrWhiteSpace(model))model=kind;
                    int http=(ushort)Marshal.ReadInt16(p,HttpPortOffset);
                    string root=new UriBuilder("http",ip,http==0?80:http).Uri.AbsoluteUri;
                    int port=Marshal.ReadInt32(p,68);
                    var fields=new Dictionary<string,string>{
                        {"kind",kind},{"serial",ReadText(p,SerialOffset,48)},{"firmware",ReadText(p,FirmwareOffset,128)},
                        {"mask",ReadText(p,72,64)},{"gateway",ReadText(p,136,64)}
                    };
                    // DEVICE_NET_INFO_EX: WORD wVideoInputCh, wRemoteVideoInputCh after nHttpPort.
                    int inputs=(ushort)Marshal.ReadInt16(p,HttpPortOffset+2);
                    int remote=(ushort)Marshal.ReadInt16(p,HttpPortOffset+4);
                    if(inputs<=4096)fields["videoInputs"]=inputs.ToString();
                    if(remote<=4096)fields["remoteVideoInputs"]=remote.ToString();
                    int init=Marshal.ReadByte(p,initOffset)&3;
                    if(init==1 || init==2)fields["initialization"]=init==1?"new":"ready";
                    if(init==1)fields["init_email"]=(Marshal.ReadByte(p,initOffset+1)&2)!=0?"yes":"no";
                    if(port>0 && port<=65535)fields["port"]=port.ToString();
                    var device=new Device {IP=ip,MAC=NormalMac(ReadText(p,200,40)),Model=model,Info=fields,
                        Source="SDK Intelbras/Dahua",URL=root+"onvif/device_service",WebURL=root};
                    lock(records)records[device.Identity]=device;
            };
            if(includeLocal){
                try{Broadcast(local,delegate(IntPtr p,IntPtr context){collect(p,null);});}
                catch(Exception err){warnings.Add(err.Message);}
            }
            for(int start=0;start<targets.Length;start+=256){
                var batch=targets.Skip(start).Take(256).ToArray();
                var allowed=new HashSet<string>(batch);
                var query=Sized(QuerySize);
                BitConverter.GetBytes(batch.Length).CopyTo(query,4);
                for(int i=0;i<batch.Length;i++)Put(query,8+i*64,64,batch[i]);
                Found callback=delegate(IntPtr p,IntPtr context){
                    collect(p,allowed);
                };
                if(!CLIENT_SearchDevicesByIPs(query,callback,IntPtr.Zero,local,5000))
                    warnings.Add("Falha no lote "+batch[0]+" a "+batch[batch.Length-1]+" (SDK 0x"+CLIENT_GetLastError().ToString("X8")+").");
                GC.KeepAlive(callback);
            }
        } finally {CLIENT_Cleanup();}
        var result=new DiscoveryResult();
        result.Devices.AddRange(records.Values);
        result.Warnings.AddRange(warnings);
        return result;
    }
}


