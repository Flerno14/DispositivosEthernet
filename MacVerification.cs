using System;
using System.Collections.Generic;
using System.Linq;
using System.Net;
using System.Net.NetworkInformation;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using System.Threading;

internal static class MacVerification {
    internal static string Normalize(string value) {
        string raw=(value??"").Trim();
        if(raw.Length==14 && Regex.IsMatch(raw,@"\A[0-9A-Fa-f]{4}(?:\.[0-9A-Fa-f]{4}){2}\z"))raw=raw.Replace(".","");
        string digits=raw.Replace("-","").Replace(":","").ToUpperInvariant();
        if (!Regex.IsMatch(digits,@"\A[0-9A-F]{12}\z") || digits=="000000000000" || (Convert.ToInt32(digits.Substring(0,2),16)&1)!=0) return "";
        return string.Join("-",Enumerable.Range(0,6).Select(i=>digits.Substring(i*2,2)));
    }

    // MIB_IPNET_ROW2 and its leading SOCKADDR_INET, as defined by netioapi.h.
    [StructLayout(LayoutKind.Explicit,Size=88)]
    struct Neighbor {
        [FieldOffset(0)] public ushort family;
        [FieldOffset(4)] public uint ip;
        [FieldOffset(28)] public uint index;
        [FieldOffset(40)] public uint firstFour;
        [FieldOffset(44)] public ushort lastTwo;
        [FieldOffset(72)] public uint length;
    }
    [DllImport("iphlpapi.dll")]
    static extern uint ResolveIpNetEntry2(ref Neighbor row, IntPtr source);

    internal static string Resolve(Cable link,string address) {
        IPAddress ip;
        if(!IPAddress.TryParse(address,out ip) || ip.AddressFamily!=AddressFamily.InterNetwork ||
           ip.Equals(link.IP) || link.Mask==null || link.OutsideSubnet(address))return "";
        var adapter=NetworkInterface.GetAllNetworkInterfaces().FirstOrDefault(n=>n.Id==link.Id);
        if(adapter==null)return "";
        var row=new Neighbor{family=2,ip=BitConverter.ToUInt32(ip.GetAddressBytes(),0),index=(uint)adapter.GetIPProperties().GetIPv4Properties().Index};
        if(ResolveIpNetEntry2(ref row,IntPtr.Zero)!=0 || row.length!=6)return "";
        return Normalize(BitConverter.ToString(BitConverter.GetBytes(row.firstFour).Concat(BitConverter.GetBytes(row.lastTwo)).ToArray()));
    }

    internal static Device Match(IEnumerable<Device> replies,string expectedMac,string fixedIp) {
        string mac=Normalize(expectedMac);
        if(mac=="")return null;
        var hits=replies.Where(d=>Normalize(d.MAC)==mac && (fixedIp==null || fixedIp==d.IP)).ToList();
        if(hits.Select(d=>d.IP).Distinct().Count()!=1)return null;
        var hit=hits.First();
        return replies.Any(d=>d.IP==hit.IP && Normalize(d.MAC)!="" && Normalize(d.MAC)!=mac)?null:hit;
    }

    internal static bool PanelResponds(Cable link,Uri uri) {
        var req=(HttpWebRequest)WebRequest.Create(uri);
        req.Method="HEAD";req.AllowAutoRedirect=false;req.Proxy=null;req.Timeout=1500;req.KeepAlive=false;
        req.ServicePoint.BindIPEndPointDelegate=delegate{return new IPEndPoint(link.IP,0);};
        try {using(req.GetResponse())return true;}
        catch(WebException e){
            using(var response=e.Response as HttpWebResponse)
                return response!=null && (response.StatusCode==HttpStatusCode.Unauthorized ||
                    response.StatusCode==HttpStatusCode.Forbidden || response.StatusCode==HttpStatusCode.MethodNotAllowed);
        }
    }

    internal static string CompareNetwork(Request r,Port p,string ip){
        string summary="IP "+p.CurrentIP+" · Prefixo "+(p.Prefix.HasValue?"/"+p.Prefix:"?")+
            " · DHCP "+(p.Automatic.HasValue?(p.Automatic.Value?"ativo":"inativo"):"?")+
            " · Gateway "+(p.Gateway==null?"?":p.Gateway==""?"nenhum":p.Gateway);
        IPAddress router;
        if(String.IsNullOrEmpty(r.token) || p.Token!=r.token || p.CurrentIP!=ip || (!r.dhcp && ip!=r.address) ||
           (!String.IsNullOrWhiteSpace(p.Mac) && Normalize(p.Mac)!=Normalize(r.mac)) ||
           p.Automatic!=r.dhcp || !p.Prefix.HasValue || p.Prefix<1 || p.Prefix>32 || p.Gateway==null ||
           (p.Gateway!="" && (!IPAddress.TryParse(p.Gateway,out router) || router.AddressFamily!=AddressFamily.InterNetwork || router.ToString()!=p.Gateway)) ||
           (!r.dhcp && (p.Prefix!=r.prefix || ((r.gateway??r.oldGateway)!=null && p.Gateway!=(r.gateway??r.oldGateway)))))
            throw new Exception("Leitura incompleta ou divergente. "+summary);
        return summary;
    }

    static Port ReadBack(Request r,IPAddress local,Uri service,string ip,out string warning) {
        warning="";
        if(String.IsNullOrWhiteSpace(r.user) || String.IsNullOrEmpty(r.password))
            throw new Exception("Informe o acesso para reler a configuração.");
        Port p;
        if(r.mode=="web"){
            var ports=WebCamera.ReadPorts(local,service,new NetworkCredential(r.user,r.password));
            if((r.token??"").StartsWith("sdk:",StringComparison.Ordinal)){
                p=ports.SingleOrDefault(x=>Normalize(x.Mac)==Normalize(r.mac)&&x.CurrentIP==ip);
                if(p!=null)p.Token=r.token;
            }else p=ports.SingleOrDefault(x=>x.Token==r.token);
        }else{
            var xml=Net.Call(local,service,r.user,r.password,new System.Xml.Linq.XElement(Net.D+"GetNetworkInterfaces"));
            p=xml.Elements(Net.D+"NetworkInterfaces").Where(x=>(string)x.Attribute("token")==r.token)
                .Select(Port.FromOnvif).SingleOrDefault();
            if(p!=null){
                if(!r.verifyOnly && !r.dhcp && r.gateway!=null && p.CurrentIP==ip && p.Automatic==false && p.Prefix==r.prefix &&
                    (String.IsNullOrWhiteSpace(p.Mac) || Normalize(p.Mac)==Normalize(r.mac))){
                    try{Gateway.Finish(local,service,r);}
                    catch(Exception e){warning=" Gateway sem confirmação no envio. "+e.Message;}
                }
                try{p.Gateway=Gateway.Single(Gateway.Read(local,service,r));}
                catch(Exception){p.Gateway=null;}
            }
        }
        if(p==null)throw new Exception("Interface original não encontrada.");
        return p;
    }

    internal static object Check(Request r,Cable link,Uri endpoint) {
        string mac=Normalize(r.mac);
        if(mac=="")throw new Exception("MAC da interface indisponível.");
        string fixedIp=r.dhcp?null:Net.V4(r.address).ToString();
        string observation="";
        for(int round=0;round<4;round++) {
            var replies=new List<Device>();
            try {replies.AddRange(VendorDiscovery.Discover(link.IP));} catch(SocketException e){observation=e.Message;}
            string target=fixedIp??endpoint.Host;
            var candidates=new List<string>{target};
            if(r.dhcp) {
                // Cache entries only nominate candidates; each requires a fresh reply.
                candidates.AddRange(Net.ReadArp(link.IP).Where(d=>Normalize(d.MAC)==mac).Select(d=>d.IP).Distinct().Take(3));
            }
            foreach(string candidate in candidates.Distinct()){
                string arp=Resolve(link,candidate);
                if(arp!="")replies.Add(new Device{IP=candidate,MAC=arp,Source="ARP ativo"});
            }
            var found=Match(replies,mac,fixedIp);
            if(found!=null){
                r.CheckTarget(found.IP);
                var service=new UriBuilder(endpoint){Host=found.IP}.Uri;
                Uri panel;
                if(!Uri.TryCreate(found.WebURL,UriKind.Absolute,out panel) || panel.Host!=found.IP)
                    panel=new UriBuilder(String.IsNullOrEmpty(r.panel)?endpoint:new Uri(r.panel)){Host=found.IP,Path="/",Query="",Fragment=""}.Uri;
                Uri onvif= !string.IsNullOrEmpty(r.onvif)?new UriBuilder(r.onvif){Host=found.IP}.Uri:r.mode=="onvif"?service:new Uri(panel,"/onvif/device_service");
                string message="MAC "+mac+" confirmado em "+found.IP+" ("+found.Source+").";
                if(r.dhcp)message+=" Endereço observado após o pedido de DHCP.";
                message+=PanelResponds(link,panel)?" O painel web respondeu.":" Sem resposta HTTP confirmada do painel.";
                bool networkConfirmed=false;
                object network=null;
                try{
                    string gatewayWarning;
                    var actual=ReadBack(r,link.IP,service,found.IP,out gatewayWarning);
                    message+=gatewayWarning;
                    if(!String.IsNullOrWhiteSpace(actual.Mac) && Normalize(actual.Mac)!=mac)
                        throw new Exception("MAC divergente na leitura da interface.");
                    network=new {address=actual.CurrentIP,prefix=actual.Prefix,gateway=actual.Gateway,dhcp=actual.Automatic};
                    string summary=CompareNetwork(r,actual,found.IP);
                    message+=" Rede confirmada. "+summary;
                    networkConfirmed=true;
                }catch(Exception e){message+=" Configuração pendente. "+e.Message;}
                return new {confirmed=true,networkConfirmed,network,ip=found.IP,mac=mac,url=service.AbsoluteUri,panel=panel.AbsoluteUri,onvif=onvif.AbsoluteUri,outside=link.OutsideSubnet(found.IP),source=found.Source,message=message};
            }
            if(replies.Any(d=>d.IP==target && Normalize(d.MAC)!="" && Normalize(d.MAC)!=mac))
                observation="Outro MAC respondeu em "+target+".";
            else if(replies.Any(d=>Normalize(d.MAC)==mac))
                observation="O MAC foi visto em "+string.Join(", ",replies.Where(d=>Normalize(d.MAC)==mac).Select(d=>d.IP).Distinct())+".";
            if(round<3)Thread.Sleep(500);
        }
        return new {confirmed=false,message=("MAC "+mac+" ainda sem confirmação"+(fixedIp==null?"":" em "+fixedIp)+". "+observation).Trim()};
    }
}



