using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.NetworkInformation;
using System.Net.Sockets;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using System.Xml;
using System.Xml.Linq;

public class Cable {
 public string Id,Name,Description;
 public IPAddress IP,Mask;
 public string[] Routers;
 public bool Up, Wireless;
 public override string ToString(){
  var state=Up?(IP==null?"conectada, aguardando IPv4":IP.ToString()):"sem link";
  return Name+"   ·   "+state+"   ·   "+Description;
 }
 public bool SameConnection(Cable other){
  return other!=null && Id==other.Id && Up==other.Up && Equals(IP,other.IP) && Equals(Mask,other.Mask);
 }
 static bool HasPhysicalBus(string interfaceId){
  const string connections=@"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Control\Network\{4d36e972-e325-11ce-bfc1-08002be10318}\";
  try{
   string pnp=Microsoft.Win32.Registry.GetValue(connections+interfaceId+@"\Connection","PnpInstanceID","") as string;
   return pnp!=null && (pnp.StartsWith(@"PCI\",StringComparison.OrdinalIgnoreCase) || pnp.StartsWith(@"USB\",StringComparison.OrdinalIgnoreCase));
  }catch(System.Security.SecurityException){return false;}
   catch(UnauthorizedAccessException){return false;}
 }
 internal static bool SupportsDiscovery(NetworkInterfaceType type){
  return type==NetworkInterfaceType.Wireless80211 || type.ToString().Contains("Ethernet");
 }
 public static Cable[] All(){
  return (from n in NetworkInterface.GetAllNetworkInterfaces()
    where SupportsDiscovery(n.NetworkInterfaceType) && n.Supports(NetworkInterfaceComponent.IPv4)
    let up=n.OperationalStatus==OperationalStatus.Up
    let physical=HasPhysicalBus(n.Id)
    let wireless=n.NetworkInterfaceType==NetworkInterfaceType.Wireless80211
    let props=n.GetIPProperties()
    from entry in props.UnicastAddresses.Where(a=>up && a.Address.AddressFamily==AddressFamily.InterNetwork && a.DuplicateAddressDetectionState==DuplicateAddressDetectionState.Preferred).DefaultIfEmpty()
    orderby (entry!=null) descending, up descending, physical descending, wireless, n.Name, entry==null?"":entry.Address.ToString()
    select new Cable{Routers=props.GatewayAddresses.Select(g=>g.Address.ToString()).ToArray(),Wireless=wireless,Id=n.Id,Name=n.Name,Description=n.Description,IP=entry==null?null:entry.Address,Mask=entry==null?null:entry.IPv4Mask,Up=up}).ToArray();
 }
 public bool OutsideSubnet(string address){
  IPAddress remote;
  if(IP==null||Mask==null||!IPAddress.TryParse(address,out remote)||remote.AddressFamily!=AddressFamily.InterNetwork)return false;
  var local=IP.GetAddressBytes();var peer=remote.GetAddressBytes();var mask=Mask.GetAddressBytes();
  for(int i=0;i<4;i++)if((local[i]&mask[i])!=(peer[i]&mask[i]))return true;
  return false;
 }
}
public class Device {
 public Dictionary<string,string> Info=new Dictionary<string,string>();
 public string IP,MAC="",Source,URL,Model,WebURL;
 public bool OutsideSubnet;
 internal string Identity {get{return IP+"/"+MacVerification.Normalize(MAC);}}
 public override string ToString(){return String.Join("     ",new[]{IP,Model,Source,MAC,OutsideSubnet?"fora da sub-rede":null}.Where(s=>!String.IsNullOrWhiteSpace(s)));}
}
public class DiscoveryResult {
 public readonly List<Device> Devices=new List<Device>();
 // IP-only observations are not identities. Attach them only when unambiguous.
 internal void Consolidate(IEnumerable<Device> observations){
  // Keep live duplicates and conflicting IPs. Suppress only a cache-only alias
  // when the SDK has just confirmed this MAC and a serial at another address.
  var all=observations.ToList();
  var verified=new HashSet<string>(all.Where(d=>d.Source=="SDK Intelbras/Dahua" &&
      d.Info.ContainsKey("serial") && !String.IsNullOrWhiteSpace(d.Info["serial"]))
      .Select(d=>MacVerification.Normalize(d.MAC)).Where(m=>m!=""));
  foreach(var group in all.GroupBy(d=>d.IP)){
   if(group.All(d=>d.Source=="Cache ARP") && group.Select(d=>d.Identity).Distinct().Count()==1 &&
      verified.Contains(MacVerification.Normalize(group.First().MAC)))continue;
   var identified=group.Where(d=>MacVerification.Normalize(d.MAC)!="").GroupBy(d=>d.Identity).ToList();
   bool conflict=identified.Count>1;
   if(conflict)Warnings.Add("Possível conflito de IP em "+group.Key+" ("+identified.Count+" MACs).");
   if(!conflict){Devices.Add(Combine(group));continue;}
   foreach(var identity in identified){
    var device=Combine(identity);
    device.Info["conflict"]="true";
    Devices.Add(device);
   }
  }
 }
 static Device Combine(IEnumerable<Device> records){
  var ordered=records.OrderBy(d=>d.Source=="Cache ARP"?3:d.Source=="Resposta ICMP"?2:d.Source=="ONVIF"?1:0).ToList();
  var result=ordered[0];
  // Keep display provenance separate from the primary source used for safety checks.
  result.Info["origins"]=String.Join(" + ",ordered.Select(d=>d.Source).Distinct());
  result.Info["mac_origins"]=String.Join(" + ",ordered.Where(d=>MacVerification.Normalize(d.MAC)!="").Select(d=>d.Source).Distinct());
  result.MAC=ordered.Select(d=>MacVerification.Normalize(d.MAC)).FirstOrDefault(m=>m!="")??"";
  foreach(var other in ordered.Skip(1)){
   if(other.Source=="ONVIF")result.URL=other.URL;
   if(String.IsNullOrEmpty(result.WebURL)&&other.Source!="Resposta ICMP")result.WebURL=other.WebURL;
   string kind;
   if(!String.IsNullOrEmpty(other.Model)&&(String.IsNullOrEmpty(result.Model)||(result.Info.TryGetValue("kind",out kind)&&kind==result.Model)))result.Model=other.Model;
   foreach(var item in other.Info){
    string current;
    if(item.Key=="initialization" && result.Info.TryGetValue(item.Key,out current) && current!=item.Value){
     result.Info[item.Key]="unknown";continue;
    }
    if(!result.Info.TryGetValue(item.Key,out current)||String.IsNullOrWhiteSpace(current))result.Info[item.Key]=item.Value;
   }
  }
  var names=ordered.Select(d=>d.Source).Where(n=>n!="Cache ARP"&&n!="Resposta ICMP").Distinct().ToArray();
  if(names.Length!=0)result.Source=String.Join(" + ",names);
  return result;
 }
 public readonly List<string> Warnings=new List<string>();
}
public static class Net {
 public static XNamespace D="http://www.onvif.org/ver10/device/wsdl", T="http://www.onvif.org/ver10/schema", S="http://www.w3.org/2003/05/soap-envelope";
 public static XDocument Read(Stream s){
  using(var r=XmlReader.Create(s,new XmlReaderSettings{XmlResolver=null,DtdProcessing=DtdProcessing.Prohibit,MaxCharactersInDocument=1048576}))return XDocument.Load(r);
 }
 static List<Device> DiscoverOnvif(IPAddress local){
  var found=new Dictionary<string,Device>();
  using(var udp=new UdpClient(new IPEndPoint(local,0))){
   udp.Client.SetSocketOption(SocketOptionLevel.IP,SocketOptionName.MulticastInterface,local.GetAddressBytes());
   udp.Client.ReceiveTimeout=250;
   string id="urn:uuid:"+Guid.NewGuid();
   var probe=Encoding.UTF8.GetBytes("<s:Envelope xmlns:s='"+S+"' xmlns:a='http://schemas.xmlsoap.org/ws/2004/08/addressing' xmlns:d='http://schemas.xmlsoap.org/ws/2005/04/discovery'><s:Header><a:MessageID>"+id+"</a:MessageID><a:To>urn:schemas-xmlsoap-org:ws:2005:04:discovery</a:To><a:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</a:Action></s:Header><s:Body><d:Probe/></s:Body></s:Envelope>");
   var multicast=new IPEndPoint(IPAddress.Parse("239.255.255.250"),3702);
   var watch=Stopwatch.StartNew(); long next=0;
   while(watch.ElapsedMilliseconds<3600){
    if(watch.ElapsedMilliseconds>=next){udp.Send(probe,probe.Length,multicast);next+=1500;}
    IPEndPoint peer=new IPEndPoint(IPAddress.Any,0);
    try{
     XDocument xml; using(var stream=new MemoryStream(udp.Receive(ref peer)))xml=Read(stream);
     if(!xml.Descendants().Any(x=>x.Name.LocalName=="RelatesTo" && x.Value.Trim()==id))continue;
     foreach(var field in xml.Descendants().Where(x=>x.Name.LocalName=="XAddrs"))
      foreach(var addr in field.Value.Split((char[])null,StringSplitOptions.RemoveEmptyEntries)){
       Uri u;
       if(Uri.TryCreate(addr,UriKind.Absolute,out u) && u.Host==peer.Address.ToString() && u.UserInfo=="" && (u.Scheme=="http"||u.Scheme=="https") && u.AbsolutePath.ToLowerInvariant().Contains("onvif"))
       {
        Device entry;
        if(!found.TryGetValue(u.Host,out entry))found[u.Host]=entry=new Device{IP=u.Host,URL=u.AbsoluteUri,Source="ONVIF"};
        if(u.Scheme=="https")entry.URL=u.AbsoluteUri;
        if(field.Parent!=null && field.Parent.Elements().Any(x=>
            (x.Name.LocalName=="Types"||x.Name.LocalName=="Scopes") &&
            x.Value.Split((char[])null,StringSplitOptions.RemoveEmptyEntries).Any(t=>
                x.Name.LocalName=="Types" ? t.Split(':').Last()=="NetworkVideoTransmitter" :
                t.Equals("onvif://www.onvif.org/type/video_encoder",StringComparison.OrdinalIgnoreCase))))
            entry.Info["onvifVideo"]="yes";
       }
      }
    }catch(SocketException e){if(e.SocketErrorCode!=SocketError.TimedOut)throw;}catch(XmlException){}
   }
  }
  return found.Values.ToList();
 }
 internal static List<Device> ReadArp(IPAddress local){
  var found=new Dictionary<string,Device>();
  var start=new ProcessStartInfo(Path.Combine(Environment.SystemDirectory,"arp.exe"),"-a -N "+local){UseShellExecute=false,CreateNoWindow=true,RedirectStandardOutput=true};
  using(var p=Process.Start(start))foreach(Match m in Regex.Matches(p.StandardOutput.ReadToEnd(),@"(?im)^\s*(\d+(?:\.\d+){3})\s+([0-9a-f]{2}(?:-[0-9a-f]{2}){5})\s+")){
   string ip=m.Groups[1].Value,mac=m.Groups[2].Value.ToUpperInvariant();
   if((Convert.ToInt32(mac.Substring(0,2),16)&1)!=0 || mac=="00-00-00-00-00-00")continue;
   var entry=new Device{IP=ip,MAC=mac,URL="http://"+ip+"/onvif/device_service",Source="Cache ARP"};
   found[entry.Identity]=entry;
  }
  return found.Values.ToList();
 }
 internal static DiscoveryResult SearchSdk(Cable link,List<string> addresses,bool includeLocal=false) {
  if(addresses.Count==0&&!includeLocal)return new DiscoveryResult();
  if(String.IsNullOrEmpty(CameraInit.EmbeddedRoot)){
   var partialResult=new DiscoveryResult();
   partialResult.Warnings.Add("SDK indisponível. Exibindo respostas das outras fontes.");
   return partialResult;
  }
  try {return CameraInit.Search(link.IP.ToString(),addresses.ToArray(),includeLocal);}
  catch(Exception e){
   var result=new DiscoveryResult();
   result.Warnings.Add("Busca por SDK: "+e.Message);
   return result;
  }
 }
 // Only enrich live, on-link responders. Cached entries never initiate SDK queries.
 internal static List<string> LocalResponders(Cable link,IEnumerable<Device> replies){
  var seen=new HashSet<string>();
  var addresses=new List<string>();
  if(link.Mask==null || link.IP==null)return addresses;
  var mask=link.Mask.GetAddressBytes();
  foreach(var d in replies){
   if(d.Source!="DHDiscover" && d.Source!="ONVIF")continue;
   IPAddress ip;
   if(!IPAddress.TryParse(d.IP,out ip)||ip.AddressFamily!=AddressFamily.InterNetwork||
      ip.Equals(link.IP)||link.OutsideSubnet(d.IP))continue;
   var bytes=ip.GetAddressBytes();
   if(bytes[0]==0||bytes[0]==127||bytes[0]>=224)continue;
   if(mask[3]<254 && (Enumerable.Range(0,4).All(i=>(bytes[i]&~mask[i])==0)||
      Enumerable.Range(0,4).All(i=>(bytes[i]|mask[i])==255)))continue;
   if(seen.Add(ip.ToString()))addresses.Add(ip.ToString());
  }
  return addresses;
 }
 internal static IEnumerable<IGrouping<string,Device>> CacheAliases(IEnumerable<Device> devices){
  return devices.GroupBy(d=>MacVerification.Normalize(d.MAC))
   .Where(g=>g.Key!="" && g.All(d=>d.Source=="Cache ARP" && !d.Info.ContainsKey("conflict")) &&
          g.Select(d=>d.IP).Distinct().Skip(1).Any());
 }
 internal static DiscoveryResult FinishDiscovery(DiscoveryResult result,IEnumerable<Device> replies,
     DiscoveryResult sdk,Func<IEnumerable<Device>> readArp,Func<DiscoveryResult> retryLocal=null){
  result.Warnings.AddRange(sdk.Warnings);
  var observations=new List<Device>(sdk.Devices);
  observations.AddRange(replies);
  try{observations.AddRange(readArp());}
  catch(Exception e){result.Warnings.Add("Cache ARP: "+e.Message);}
  if(retryLocal!=null){
   var missing=new HashSet<string>(CacheAliases(observations).Select(g=>g.Key));
   if(missing.Count!=0){
    // Repeat broadcast only; never use a stale ARP address as a target.
    var retry=retryLocal();
    result.Warnings.AddRange(retry.Warnings);
    observations.AddRange(retry.Devices.Where(d=>missing.Contains(MacVerification.Normalize(d.MAC))));
   }
  }
  result.Consolidate(observations);
  foreach(var group in CacheAliases(result.Devices)){
   var ips=String.Join(", ",group.Select(d=>d.IP).Distinct().OrderBy(ip=>ip));
   foreach(var d in group)d.Info["arp_candidates"]=ips;
  }
  return result;
 }
 internal static DiscoveryResult LocalReplies(Cable link){
  var local=link.IP;

  Func<List<Device>>[] providers={() => DiscoverOnvif(local),() => VendorDiscovery.Discover(local)};
  string[] names={"ONVIF","Descoberta do fabricante"};
  var tasks=providers.Select(provider=>System.Threading.Tasks.Task.Run(provider)).ToArray();
  var result=new DiscoveryResult();
  var devices=new List<Device>();
  for(int i=0;i<tasks.Length;i++){
   List<Device> replies;
   try{replies=tasks[i].GetAwaiter().GetResult();}
   catch(Exception ex){result.Warnings.Add(names[i]+": "+ex.Message);continue;}
   devices.AddRange(replies);
  }
  result.Devices.AddRange(devices);
  return result;
 }
 public static DiscoveryResult Discover(Cable link,Action<string,int,int> report=null){
  if(report!=null)report("local",0,0);
  var replies=LocalReplies(link);
  var result=new DiscoveryResult();
  result.Warnings.AddRange(replies.Warnings);
  var devices=replies.Devices;
  var addresses=LocalResponders(link,devices);
  if(addresses.Count>1024)result.Warnings.Add("Complemento pelo SDK limitado a 1.024 equipamentos.");
  if(report!=null)report("sdk",0,0);
  var sdk=SearchSdk(link,addresses.Take(1024).ToList(),true);
  if(report!=null)report("merge",0,0);
  return FinishDiscovery(result,devices,sdk,()=>ReadArp(link.IP),()=>SearchSdk(link,new List<string>(),true));
 }
 public static IPAddress V4(string s){
  IPAddress ip;
  if(!Regex.IsMatch(s,@"^(0|[1-9][0-9]{0,2})(\.(0|[1-9][0-9]{0,2})){3}$")||!IPAddress.TryParse(s,out ip))throw new Exception("Informe um IPv4 válido.");
  byte first=ip.GetAddressBytes()[0];
  if(first==0||first==127||first>=224)throw new Exception("Informe um IPv4 de dispositivo válido.");
  return ip;
 }
 public static IPAddress StaticAddress(string address,int prefix){
   var ip=V4(address); if(prefix<1||prefix>32)throw new Exception("Prefixo inválido.");
   uint value=0;foreach(byte b in ip.GetAddressBytes())value=(value<<8)|b;
   uint mask=uint.MaxValue>>prefix;
   if(prefix<31 && ((value&mask)==0||(value&mask)==mask))throw new Exception("O IPv4 escolhido é endereço de rede ou broadcast.");
   return ip;
 }
 public static XElement Settings(string token,bool dhcp,string address,int prefix){
  var cfg=new XElement(T+"IPv4",new XElement(T+"Enabled",true));
  if(!dhcp){
   cfg.Add(new XElement(T+"Manual",new XElement(T+"Address",StaticAddress(address,prefix)),new XElement(T+"PrefixLength",prefix)));
  }
  cfg.Add(new XElement(T+"DHCP",dhcp));
  return new XElement(D+"SetNetworkInterfaces",new XElement(D+"InterfaceToken",token),new XElement(D+"NetworkInterface",cfg));
 }
 public static XElement Call(IPAddress local,Uri url,string user,string password,XElement operation,TimeSpan offset=default(TimeSpan),bool sendToken=true){
  byte[] nonce=new byte[20];using(var rng=RandomNumberGenerator.Create())rng.GetBytes(nonce);
  string created=DateTime.UtcNow.Add(offset).ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",System.Globalization.CultureInfo.InvariantCulture);
  string digest;using(var sha=SHA1.Create())digest=Convert.ToBase64String(sha.ComputeHash(nonce.Concat(Encoding.UTF8.GetBytes(created+password)).ToArray()));
  XNamespace w="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd",u="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd";
  string baseUri="http://docs.oasis-open.org/wss/2004/01/";
  var token=new XElement(w+"UsernameToken",new XElement(w+"Username",user),new XElement(w+"Password",new XAttribute("Type",baseUri+"oasis-200401-wss-username-token-profile-1.0#PasswordDigest"),digest),new XElement(w+"Nonce",new XAttribute("EncodingType",baseUri+"oasis-200401-wss-soap-message-security-1.0#Base64Binary"),Convert.ToBase64String(nonce)),new XElement(u+"Created",created));
  var envelope=new XElement(S+"Envelope",sendToken?new XElement(S+"Header",new XElement(w+"Security",token)):null,new XElement(S+"Body",operation));
  byte[] bytes=Encoding.UTF8.GetBytes(envelope.ToString(SaveOptions.DisableFormatting));
  var req=(HttpWebRequest)WebRequest.Create(url);req.Method="POST";req.Proxy=null;req.AllowAutoRedirect=false;req.KeepAlive=false;req.Timeout=7000;req.ReadWriteTimeout=7000;
  req.ServicePoint.BindIPEndPointDelegate=delegate{return new IPEndPoint(local,0);};
  var creds=new CredentialCache();creds.Add(url,"Digest",new NetworkCredential(user,password));req.Credentials=creds;
  req.ContentType="application/soap+xml; charset=utf-8; action=\""+D.NamespaceName+"/"+operation.Name.LocalName+"\"";req.ContentLength=bytes.Length;
  using(var s=req.GetRequestStream())s.Write(bytes,0,bytes.Length);
  HttpWebResponse res;
  try{res=(HttpWebResponse)req.GetResponse();}catch(WebException ex){res=ex.Response as HttpWebResponse;if(res==null)throw;}
  using(res)using(var stream=res.GetResponseStream()){
   if(res.StatusCode==HttpStatusCode.Unauthorized)throw new Exception("Acesso negado. Confira a conta ONVIF e o horário do aparelho.");
   var doc=Read(stream);var body=doc.Root.Element(S+"Body");
   var fault=body==null?null:body.Element(S+"Fault");
   if(fault!=null)throw new Exception("Resposta ONVIF: "+(string)(fault.Descendants(S+"Text").FirstOrDefault()??fault));
   var reply=body==null?null:body.Element(D+(operation.Name.LocalName+"Response"));
   if(reply==null||(int)res.StatusCode>=300)throw new Exception("Resposta inesperada. Confira a porta e o endereço ONVIF.");
   return reply;
  }
 }
}



