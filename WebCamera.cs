using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Text.RegularExpressions;

internal static partial class WebCamera {
    private sealed class ChallengeCredentials : ICredentials {
        internal readonly CredentialCache Cache = new CredentialCache();
        internal bool Used;
        public NetworkCredential GetCredential(Uri uri,string scheme) {
            var credential=Cache.GetCredential(uri,scheme);
            if(credential!=null)Used=true;
            return credential;
        }
    }
    private sealed class InvalidCgiParameter:Exception{internal InvalidCgiParameter():base("O serviço CGI respondeu HTTP 400. Confira o suporte do modelo."){} }
    private static string Request(IPAddress local, Uri device, NetworkCredential account, string query, string service="configManager", Action authenticated=null) {
        var endpoint = new Uri(device, "/cgi-bin/"+service+".cgi?" + query);
        var request = (HttpWebRequest)WebRequest.Create(endpoint);
        request.Proxy = null;
        request.AllowAutoRedirect = false;
        request.KeepAlive = false;
        request.Timeout = request.ReadWriteTimeout = 7000;
        request.ServicePoint.BindIPEndPointDelegate = delegate { return new IPEndPoint(local, 0); };
        var credentials = new ChallengeCredentials();
        credentials.Cache.Add(endpoint, "Digest", account);
        if (endpoint.Scheme == "https") credentials.Cache.Add(endpoint, "Basic", account);
        request.Credentials = credentials;
        HttpWebResponse response;
        try { response = (HttpWebResponse)request.GetResponse(); }
        catch (WebException e) {
            response = e.Response as HttpWebResponse;
            if (response == null) throw;
        }
        using (response) {
            if (response.StatusCode == HttpStatusCode.Unauthorized)
                throw new UnauthorizedAccessException("Acesso web recusado. Confira a conta do painel e o método de autenticação CGI.");
            if (response.StatusCode == HttpStatusCode.Forbidden)
                throw new Exception("A conta web não tem permissão para esta operação.");
            if (response.StatusCode == HttpStatusCode.BadRequest)throw new InvalidCgiParameter();
            if (response.StatusCode != HttpStatusCode.OK)
                throw new Exception("O serviço CGI respondeu HTTP " + (int)response.StatusCode + ". Confira a porta e se o modelo oferece acesso CGI.");
            if(credentials.Used && authenticated!=null)authenticated();
            using (var reader = new StreamReader(response.GetResponseStream())) {
                var buffer = new char[131073];
                int length = reader.ReadBlock(buffer, 0, buffer.Length);
                if (length == buffer.Length) throw new Exception("Resposta CGI excedeu o tamanho esperado.");
                return new string(buffer, 0, length).Trim();
            }
        }
    }

    internal static Port[] ReadPorts(IPAddress local, Uri device, NetworkCredential account) {
        string reply = Request(local, device, account, "action=getConfig&name=Network");
        var ports = new Dictionary<string, Port>();
        foreach (Match match in Regex.Matches(reply, @"(?im)^table\.Network\.([a-z0-9_-]+)\.(IPAddress|PhysicalAddress|SubnetMask|DefaultGateway|DhcpEnable)=([^\r\n]*)")) {
            string name = match.Groups[1].Value;
            Port port;
            if (!ports.TryGetValue(name, out port)) ports[name] = port = new Port { Token = name };
            string value = match.Groups[3].Value.Trim();
            if (match.Groups[2].Value.Equals("IPAddress", StringComparison.OrdinalIgnoreCase)) {
                IPAddress ip;
                if (IPAddress.TryParse(value, out ip) && ip.AddressFamily == System.Net.Sockets.AddressFamily.InterNetwork)
                    port.CurrentIP = port.Addresses = ip.ToString();
            } else if (match.Groups[2].Value.Equals("PhysicalAddress", StringComparison.OrdinalIgnoreCase)) port.Mac = value;
            else if (match.Groups[2].Value.Equals("DefaultGateway", StringComparison.OrdinalIgnoreCase)) port.Gateway = value=="0.0.0.0" ? "" : value;
            else if (match.Groups[2].Value.Equals("SubnetMask", StringComparison.OrdinalIgnoreCase)) port.Prefix = Port.ParseMask(value);
            else {
                bool enabled;
                if (Boolean.TryParse(value, out enabled)) port.Automatic = enabled;
                else if (value == "1" || value == "0") port.Automatic = value == "1";
            }
        }
        var result = ports.Values.Where(p => p.Addresses != null).ToArray();
        if (result.Length == 0) throw new Exception("O painel não retornou interfaces pela API CGI. Confira se o aparelho suporta essa API ou selecione ONVIF.");
        return result;
    }

    internal static string Model(IPAddress local, Uri device, NetworkCredential account) {
        string text=Request(local,device,account,"action=getDeviceType","magicBox");
        var match=Regex.Match(text,@"(?im)^type=([^\r\n]+)");
        return match.Success?match.Groups[1].Value.Trim():null;
    }

    internal static object Details(IPAddress local, Uri device, NetworkCredential account) {
        if(string.IsNullOrWhiteSpace(account.UserName)||string.IsNullOrEmpty(account.Password))throw new Exception("Informe o usuário e a senha.");
        bool verified=false;
        Action accepted=()=>verified=true;
        var fields=new Dictionary<string,string>();
        var warnings=new List<string>();
        foreach(string action in new[]{"getSystemInfo","getSoftwareVersion","getConfig"}) {
            string text;
            try {
                text=action=="getConfig" ? Request(local,device,account,"action=getConfig&name=Network","configManager",accepted)
                    : Request(local,device,account,"action="+action,"magicBox",accepted);
            } catch(UnauthorizedAccessException){throw;} catch(Exception ex) {
                warnings.Add(ex.Message);
                continue;
            }
            var values=new Dictionary<string,string>(StringComparer.OrdinalIgnoreCase);
            foreach(string line in text.Split('\n')) {
                int separator=line.IndexOf('=');
                if(separator>0) values[line.Substring(0,separator).Trim()]=line.Substring(separator+1).Trim();
            }
            Action<string,string> copy=(src,dst)=>{
                string v;if(values.TryGetValue(src,out v)&&v.Length>0)fields[dst]=new string(v.Where(c=>!Char.IsControl(c)).Take(180).ToArray());
            };
            if(action=="getSystemInfo"){
                copy("deviceType","model");copy("deviceClass","kind");copy("serialNumber","serial");
            } else if(action=="getSoftwareVersion"){
                copy("version","firmware");copy("buildDate","date");
                string version;
                if(fields.TryGetValue("firmware",out version)){
                    var match=Regex.Match(version,@"(?i)[,;]\s*build(?:\s*date)?\s*[:=]\s*(\d{4}[-/]\d{1,2}[-/]\d{1,2})");
                    if(match.Success){fields["date"]=match.Groups[1].Value;fields["firmware"]=version.Substring(0,match.Index).Trim();}
                }
            }else{
                foreach(var item in values.Where(v=>v.Key.EndsWith(".IPAddress",StringComparison.OrdinalIgnoreCase)&&v.Value==device.Host)){
                    var stem=item.Key.Substring(0,item.Key.LastIndexOf('.')+1);
                    copy(stem+"SubnetMask","mask");copy(stem+"DefaultGateway","gateway");copy(stem+"PhysicalAddress","mac");break;
                }
            }
        }
        if(!verified || fields.Count==0)throw new Exception(warnings.Count>0?string.Join(" ",warnings.Distinct()):!verified?"O equipamento não confirmou a autenticação pela API CGI.":"A conta foi aceita, mas o equipamento não retornou os dados da ficha.");
        return new {ip=device.Host,fields=fields,message=warnings.Count>0?string.Join(" ",warnings.Distinct()):"Consulta concluída."};
    }

    internal static void Apply(IPAddress local, Uri device, NetworkCredential account, string token, bool dhcp, string address, int prefix, string gateway=null, Action sending=null) {
        if (!Regex.IsMatch(token, @"\A[A-Za-z0-9_-]+\z")) throw new Exception("Interface inválida.");
        string key = "&Network." + token + ".";
        string query = "action=setConfig" + key + "DhcpEnable=" + (dhcp ? "true" : "false");
        if (!dhcp) {
            var ip = Net.StaticAddress(address, prefix);
            uint mask = uint.MaxValue << (32-prefix);
            string subnet = new IPAddress(new byte[] { (byte)(mask>>24), (byte)(mask>>16), (byte)(mask>>8), (byte)mask }).ToString();
            query += key + "IPAddress=" + ip + key + "SubnetMask=" + subnet;
            if(gateway!=null)query+=key+"DefaultGateway="+(gateway==""?"0.0.0.0":Net.V4(gateway).ToString());
        }
        if(sending!=null)sending();
        if (Request(local, device, account, query) != "OK")
            throw new Exception("O aparelho não confirmou a alteração pela API CGI.");
    }
}

