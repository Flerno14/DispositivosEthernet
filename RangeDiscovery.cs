using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Linq;
using System.Net;
using System.Net.NetworkInformation;
using System.Runtime.InteropServices;
using System.Threading.Tasks;

internal static class RangeDiscovery {
    [StructLayout(LayoutKind.Explicit, Size=28)]
    struct SocketAddress {
        [FieldOffset(0)] public ushort family;
        [FieldOffset(4)] public uint address;
    }
    [StructLayout(LayoutKind.Explicit, Size=104)]
    struct Route {
        [FieldOffset(8)] public uint index;
    }
    [DllImport("iphlpapi.dll")] static extern uint GetBestRoute2(IntPtr luid,uint index,ref SocketAddress source,ref SocketAddress destination,uint options,out Route route,out SocketAddress bestSource);
    internal static bool HasRoute(uint index,IPAddress local,IPAddress target) {
        var source=new SocketAddress{family=2,address=Native(local)};
        var dest=new SocketAddress{family=2,address=Native(target)};
        Route route; SocketAddress bestSource;
        return GetBestRoute2(IntPtr.Zero,index,ref source,ref dest,0,out route,out bestSource)==0 && route.index==index;
    }
    [DllImport("iphlpapi.dll", SetLastError=true)] static extern IntPtr IcmpCreateFile();
    [DllImport("iphlpapi.dll")] static extern bool IcmpCloseHandle(IntPtr handle);
    [DllImport("iphlpapi.dll",SetLastError=true)] static extern uint IcmpSendEcho2Ex(IntPtr handle, IntPtr evt, IntPtr apc, IntPtr context, uint source, uint dest, byte[] data, ushort length, IntPtr options, IntPtr reply, uint capacity, uint timeout);

    static uint Number(IPAddress ip) {var b=ip.GetAddressBytes();return ((uint)b[0]<<24)|((uint)b[1]<<16)|((uint)b[2]<<8)|b[3];}
    static IPAddress Address(uint n) {return new IPAddress(new byte[]{(byte)(n>>24),(byte)(n>>16),(byte)(n>>8),(byte)n});}
    static uint Native(IPAddress ip){return BitConverter.ToUInt32(ip.GetAddressBytes(),0);}

    internal static uint[] Parse(string text) {
        var parts=text.Replace('–','-').Split('-');
        if(parts.Length!=2)throw new Exception("Informe dois IPv4 separados por hífen.");
        uint first=Number(Net.V4(parts[0].Trim())),last=Number(Net.V4(parts[1].Trim()));
        if(last<first)throw new Exception("O IP final deve ser igual ou superior ao inicial.");
        if(last-first>=1024)throw new Exception("Selecione até 1.024 endereços por busca.");
        return Enumerable.Range(0,(int)(last-first+1)).Select(i=>first+(uint)i).ToArray();
    }

    static bool Echo(uint source,uint destination){
        var handle=IcmpCreateFile();
        if(handle==new IntPtr(-1))throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        try{
            IntPtr reply=Marshal.AllocHGlobal(256);
            try{
                var count=IcmpSendEcho2Ex(handle,IntPtr.Zero,IntPtr.Zero,IntPtr.Zero,source,destination,new byte[]{1},1,IntPtr.Zero,reply,256,500);
                return count>0 && Marshal.ReadInt32(reply,4)==0 && unchecked((uint)Marshal.ReadInt32(reply))==destination;
            }finally{Marshal.FreeHGlobal(reply);}
        }finally{IcmpCloseHandle(handle);}
    }

    internal static DiscoveryResult Search(Cable link,string text,Action<string,int,int> report=null) {
        return Multi(link,new[]{text},false,report);
    }
    internal static uint[] Plan(string[] ranges){
        if(ranges==null || ranges.Length==0 || ranges.Length>1024)throw new Exception("Informe as faixas IPv4.");
        var unique=new HashSet<uint>();
        foreach(string range in ranges){
            foreach(uint ip in Parse(range)){
                if(!unique.Add(ip))throw new Exception("Há faixas IPv4 sobrepostas.");
                if(unique.Count>1024)throw new Exception("Limite total de 1.024 endereços.");
            }
        }
        return unique.OrderBy(n=>n).ToArray();
    }
    internal static DiscoveryResult Multi(Cable link,string[] ranges,bool includeLocal,Action<string,int,int> report){
        var requested=Plan(ranges);
        if(report!=null)report(includeLocal?"combined":"routes",0,0);
        uint index=(uint)NetworkInterface.GetAllNetworkInterfaces().Single(n=>n.Id==link.Id).GetIPProperties().GetIPv4Properties().Index;
        var local=Number(link.IP);var mask=link.Mask==null?0:Number(link.Mask);
        var sdkTargets=new List<string>();var targets=new HashSet<uint>();int noRoute=0;
        foreach(var n in requested){
            if(n==local || (n>>24)==127)continue;
            if(mask!=0 && ~mask>1 && (n==(local&mask)||n==(local|~mask)))continue;

            sdkTargets.Add(Address(n).ToString());
            if(!HasRoute(index,link.IP,Address(n))){noRoute++;continue;}
            targets.Add(n);
        }
        var result=new DiscoveryResult();
        if(noRoute>0)result.Warnings.Add(noRoute+" endereço(s) sem rota para a busca complementar pela interface selecionada.");
        if(sdkTargets.Count==0 && !includeLocal)return result;
        var localTask=includeLocal?Task.Run(()=>Net.LocalReplies(link)):null;
        int completed=0;
        object progressLock=new object();
        if(report!=null)report("range",0,targets.Count);
        // Serialize SDK batches. Local broadcast runs alongside targeted discovery.
        var sdkSearch=Task.Run(()=>{
            if(localTask!=null){
                var found=Net.LocalResponders(link,localTask.GetAwaiter().GetResult().Devices);
                sdkTargets.AddRange(found.Take(1024).Except(sdkTargets).ToArray());
            }
            var sdkResult=Net.SearchSdk(link,sdkTargets.Take(1024).ToList(),includeLocal);
            if(sdkTargets.Count>1024){
                var extra=Net.SearchSdk(link,sdkTargets.Skip(1024).ToList());
                sdkResult.Devices.AddRange(extra.Devices);
                sdkResult.Warnings.AddRange(extra.Warnings);
            }
            return sdkResult;
        });
        var live=new ConcurrentDictionary<uint,Device>();
        var discovery=Task.Run(()=>VendorDiscovery.DiscoverRange(link.IP,index,targets.Select(Address)));
        Parallel.ForEach(targets,new ParallelOptions{MaxDegreeOfParallelism=16},n=>{
            var ip=Address(n);
            if(Echo(Native(link.IP),Native(ip))){
                var root="http://"+ip;
                live[n]=new Device{IP=ip.ToString(),URL=root+"/onvif/device_service",WebURL=root,Source="Resposta ICMP"};
            }
            if(report!=null)lock(progressLock){
                completed++;
                if(completed==targets.Count || completed%Math.Max(1,targets.Count/80)==0)
                    report("range",completed,targets.Count);
            }
        });
        if(report!=null)report("models",0,0);
        var sdk=sdkSearch.GetAwaiter().GetResult();
        var observations=new List<Device>();
        try { observations.AddRange(discovery.GetAwaiter().GetResult()); }
        catch(System.Net.Sockets.SocketException e){result.Warnings.Add("Descoberta de modelo por faixa: "+e.Message);}
        observations.AddRange(live.Values);
        if(localTask!=null){
            var found=localTask.GetAwaiter().GetResult();
            observations.AddRange(found.Devices);
            result.Warnings.AddRange(found.Warnings);
            if(Net.LocalResponders(link,found.Devices).Count>1024)result.Warnings.Add("Complemento local limitado a 1.024 equipamentos.");
        }
        if(report!=null)report("merge",0,0);
        return Net.FinishDiscovery(result,observations,sdk,
            ()=>Net.ReadArp(link.IP).Where(entry=>includeLocal||targets.Contains(Number(IPAddress.Parse(entry.IP)))),
            includeLocal ? new Func<DiscoveryResult>(()=>Net.SearchSdk(link,new List<string>(),true)) : null);
    }
}




