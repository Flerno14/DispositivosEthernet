using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Net;
using System.Text;
using System.Web.Script.Serialization;
using System.Xml.Linq;

internal sealed class Request {
    public string op, adapter, local, url, mode, user, password, token, address, range, file, mac, email, serial, previous, panel, onvif, gateway, oldGateway;
    public bool progress, allowHttp, sdkBackup, rebootReview, rpcRestart;
    internal static bool RiskModel(string model){
        string id=System.Text.RegularExpressions.Regex.Replace((model??"").ToUpperInvariant(),"[^A-Z0-9]","");
        return id.Contains("VIP9440DULTRAIAFT");
    }
    internal static void CheckRestart(string model,string version){
        if(!RiskModel(model))return;
        string release=(version??"").Trim().TrimStart('V','v').Split(',')[0].Trim();
        if(release.Length==0 || release.StartsWith("3.146.00IB001.0.R",StringComparison.OrdinalIgnoreCase))
            throw new Exception("Reinício bloqueado por precaução. VIP 9440 D Ultra IA FT com firmware 3.146.00IB001.0.R ou versão não confirmada. Houve perda de acesso após reinício. Consulte o suporte Intelbras.");
    }
    public int backupPort, restartPort, rtspPort;
    public bool sdkRestart, checkIdentity;
    public string[] conflicts, occupied;
    public string backupTransport, fileHash, reviewedModel, reviewedHardware, reviewedFirmware;
    internal static string ClockNotice(double? delta){
        if(!delta.HasValue || Math.Abs(delta.Value)<60)return "";
        var span=TimeSpan.FromMinutes(Math.Round(Math.Abs(delta.Value)/60));
        return "Atenção · relógio "+(delta>0?"adiantado":"atrasado")+" em "+(int)span.TotalHours+" h "+span.Minutes+" min em relação ao PC. Confira o fuso e o NTP antes de ajustar. ";
    }
    internal void CheckDestination(){
        if(dhcp)return;
        CheckTarget(address);
        if(address!=previous && occupied!=null && occupied.Contains(address))
            throw new Exception("O IP "+address+" já consta no inventário. Confira o equipamento e repita a busca.");
    }
    internal void CheckTarget(string ip){
        if(conflicts!=null && conflicts.Contains(ip))
            throw new Exception("Possível conflito em "+ip+". Confira os MACs e repita a busca antes de acessar o equipamento.");
    }
    public int prefix;
    public int channel, stream, eventHours;
    public EncoderValues encoderBefore, encoderNext;
    public bool sdkNetwork, storageSdk;
    public bool allEvents, includeLocal;
    public string[] ranges;
    public string[] monitored;
    public string monitorMask;
    public bool dhcp, report;
    public bool disableNtp, verifyOnly;
    internal string phase="before_send";
    public NtpSettings ntp, originalNtp;
}

public static class Engine {
    static Uri Endpoint(Request r) {
        string value=(r.url??"").Trim();
        if (!value.Contains("://")) value="http://"+value;
        Uri uri;
        if (!Uri.TryCreate(value,UriKind.Absolute,out uri) || (uri.Scheme!="http" && uri.Scheme!="https") || uri.UserInfo!="" || uri.Fragment!="")
            throw new Exception("Informe o IPv4, a porta ou a URL do equipamento.");
        Net.V4(uri.Host);
        return r.mode!="web" && uri.PathAndQuery=="/" ? new Uri(uri,"/onvif/device_service") : uri;
    }

    static object Execute(Request r) {
        if (r.op=="vendor_wizard"){
            CameraInit.Wizard();
            return new {};
        }
        if (r.op=="export_csv") return new {file=Maintenance.PickFile(true,r.report)};
        if(r.op=="compatibility")return CameraInit.Diagnostics();
        if (r.op=="backup_library") return CameraBackup.Library(r.file);
        if (r.op=="check_backup") return CameraBackup.Inspect();
        if (r.op=="pick_file") return new {file=Maintenance.PickFile()};
        if (r.op=="panel") {
            var uri=Endpoint(r);r.CheckTarget(uri.Host);
            Process.Start(new ProcessStartInfo(uri.GetLeftPart(UriPartial.Authority)+"/"){UseShellExecute=true});
            return new { };
        }
        var links=Cable.All();
        if (r.op=="links") return links.Select(c=>new {id=c.Id,mask=c.Mask==null?"":c.Mask.ToString(),routers=c.Routers,name=c.Name,description=c.Description,wireless=c.Wireless,up=c.Up,ip=c.IP==null?"":c.IP.ToString()}).ToArray();
        var link=links.FirstOrDefault(c=>c.Id==r.adapter && c.Up && c.IP!=null && c.IP.ToString()==r.local);
        if (link==null) throw new Exception("A conexão de rede mudou. Confira a placa e o IPv4.");
        if (r.op=="availability") {
            if(link.Mask==null || link.Mask.ToString()!=r.monitorMask || r.monitored==null ||
               r.monitored.Length<1 || r.monitored.Length>8 || r.monitored.Distinct().Count()!=r.monitored.Length)
                throw new Exception("Confira a interface e os equipamentos selecionados.");
            foreach(var ip in r.monitored){
                if(Net.V4(ip).ToString()!=ip || link.OutsideSubnet(ip) || links.Any(c=>c.IP!=null && c.IP.ToString()==ip))
                    throw new Exception("Destino incompatível com a interface selecionada.");
            }
            var results=new object[r.monitored.Length];
            System.Threading.Tasks.Parallel.For(0,results.Length,
                new System.Threading.Tasks.ParallelOptions{MaxDegreeOfParallelism=4},i=>{
                    string ip=r.monitored[i];
                    var watch=Stopwatch.StartNew();
                    var observedMac=MacVerification.Resolve(link,ip);
                    results[i]=new {ip,mac=observedMac,ms=watch.ElapsedMilliseconds};
                });
            if(!Cable.All().Any(c=>link.SameConnection(c)))
                throw new Exception("A interface mudou durante a verificação.");
            return results;
        }
        if (r.op=="scan") {
            Action<string,int,int> report=null;
            if(r.progress)report=(stage,done,total)=>Console.WriteLine(new JavaScriptSerializer().Serialize(new {progress=stage,done,total}));
            var scan=r.ranges!=null ? RangeDiscovery.Multi(link,r.ranges,r.includeLocal,report) : r.range==null ? Net.Discover(link,report) : RangeDiscovery.Search(link,r.range,report);
            return new { devices=scan.Devices.Select(d=>new {ip=d.IP,mac=d.MAC??"",model=d.Model??"",info=d.Info,source=d.Source,onvif=d.URL,web=d.WebURL??new Uri(d.URL).GetLeftPart(UriPartial.Authority),outside=link.OutsideSubnet(d.IP)}).ToArray(), warnings=scan.Warnings };
        }
        var endpoint=Endpoint(r);
        if(r.op=="verify_mac")return MacVerification.Check(r,link,endpoint);
        r.CheckTarget(endpoint.Host);
        if(r.op=="connectivity"){
            if(endpoint.Host!=r.previous || endpoint.Host==r.local || !String.IsNullOrEmpty(r.user) || !String.IsNullOrEmpty(r.password))
                throw new Exception("Confira a seleção do equipamento.");
            return CameraInit.Connectivity(r,link,endpoint);
        }
        if(r.op=="return_status"){
            if(endpoint.Host!=r.previous)throw new Exception("Endereço divergente na conferência de retorno.");
            return CameraInit.ReturnStatus(r,link,endpoint);
        }
        if(r.op=="apply")r.CheckDestination();
        // Read-only local SDK discovery validates MAC and serial. Writes still require credentials.
        if(r.sdkNetwork && r.op=="ports")return CameraInit.NetworkByMac(r,link,endpoint);
        if (String.IsNullOrWhiteSpace(r.user)) throw new Exception("Informe o usuário do equipamento.");
        if (r.op=="video"){
            if(endpoint.Host!=r.previous || endpoint.Scheme!="http" && endpoint.Scheme!="https")
                throw new Exception("O endereço do painel não corresponde à câmera selecionada.");
            WebCamera.Video(link.IP,endpoint,new NetworkCredential(r.user,r.password),r.channel,r.stream);
            return new {};
        }
        if(r.op=="encoder_review"||r.op=="encoder_apply")return WebCamera.Encoder(link.IP,endpoint,r);
        if(r.op=="timeline")return RpcRestart.Timeline(r,link.IP,endpoint);
        if(r.op=="storage_health"){
            if(r.mode!="web" || r.previous!=endpoint.Host || String.IsNullOrWhiteSpace(r.serial) ||
               MacVerification.Normalize(r.mac)=="" || String.IsNullOrEmpty(r.password))
                throw new Exception("Identidade ou acesso ausente para consultar armazenamento.");
            if(r.storageSdk)return CameraInit.DiskReport(r);
            return RpcRestart.DiskReport(r,link.IP,endpoint);
        }
        if(r.op=="media_check")return RpcRestart.MediaCheck(r,link.IP,endpoint);
        if(r.sdkRestart)return CameraInit.Restart(r,endpoint);
        if(r.rpcRestart)return RpcRestart.Execute(r,link.IP,endpoint);
        if(r.op=="backup_review" || r.op=="camera_backup") return CameraBackup.Export(r,link.IP,endpoint);
        if(r.op=="reconcile"){
            r.op="maintenance_identity";
            return WebCamera.SystemAction(link.IP,endpoint,r);
        }
        if(r.mode=="web" && (r.op=="sync_clock" || r.op=="reboot" || r.op=="clock_review" || r.op=="maintenance_identity" || r.op=="ntp_review" || r.op=="ntp_apply"))
            return WebCamera.SystemAction(link.IP,endpoint,r);
        if(r.op=="sync_clock" || r.op=="reboot" || r.op=="clock_review")return CameraSystem.Execute(link.IP,endpoint,r);
        if(r.op=="maintenance_identity"){
            var device=Net.Call(link.IP,endpoint,r.user,r.password,new XElement(Net.D+"GetDeviceInformation"));
            string serial=(string)device.Element(Net.D+"SerialNumber");
            if(String.IsNullOrWhiteSpace(serial))throw new Exception("A câmera não retornou o número de série para confirmação.");
            if(!String.IsNullOrEmpty(r.serial) && !String.Equals(r.serial.Trim(),serial.Trim(),StringComparison.OrdinalIgnoreCase))
                throw new Exception("O número de série mudou desde a descoberta. Busque novamente.");
            if(r.rebootReview)Request.CheckRestart((string)device.Element(Net.D+"Model"),(string)device.Element(Net.D+"FirmwareVersion"));
            return new {ip=endpoint.Host,model=(string)device.Element(Net.D+"Model"),serial=serial,hardware=(string)device.Element(Net.D+"HardwareId"),firmware=(string)device.Element(Net.D+"FirmwareVersion"),
                artifact=String.IsNullOrWhiteSpace(r.file)?null:Maintenance.Review(r.file)};
        }
        if(r.op=="initialize"){Maintenance.Initialize(r,endpoint,link);return new {}; }
        if(r.op=="restore" || r.op=="firmware"){Maintenance.Upload(r,link.IP,endpoint);return new {}; }
        var account=new NetworkCredential(r.user,r.password);
        if(r.op=="details")return WebCamera.Details(link.IP,endpoint,account);
        if(r.op=="model"){
            string model=r.mode=="web"?WebCamera.Model(link.IP,endpoint,account):
                (string)Net.Call(link.IP,endpoint,r.user,r.password,new XElement(Net.D+"GetDeviceInformation")).Element(Net.D+"Model");
            if(string.IsNullOrWhiteSpace(model))throw new Exception("O equipamento não informou o modelo neste protocolo.");
            return new {ip=endpoint.Host,model=new string(model.Where(c=>!Char.IsControl(c)).Take(120).ToArray()).Trim()};
        }
        if (r.op=="ports") {
            IEnumerable<Port> ports;
            if (r.mode=="web") ports=WebCamera.ReadPorts(link.IP,endpoint,account);
            else {
                var xml=Net.Call(link.IP,endpoint,r.user,r.password,new XElement(Net.D+"GetNetworkInterfaces"));
                string gateway=null;
                try {gateway=Gateway.Single(Gateway.Read(link.IP,endpoint,r));}
                catch(Exception){ /* Other IPv4 controls remain available on older firmware. */ }
                ports=xml.Elements(Net.D+"NetworkInterfaces").Where(n=>n.Attribute("token")!=null && n.Element(Net.T+"IPv4")!=null).Select(Port.FromOnvif).Select(p=>{p.Gateway=gateway;return p;});
            }
            return ports.Select(p=>new {token=p.Token,mac=p.Mac??"",label=p.ToString(),address=p.CurrentIP??"",prefix=p.Prefix,gateway=p.Gateway,dhcp=p.Automatic,multiple=p.MultipleManualAddresses}).ToArray();
        }
        if (r.op!="apply") throw new Exception("Operação desconhecida.");
        if (!r.dhcp) {
            var destination=Net.StaticAddress(r.address,r.prefix);
            if(links.Any(c=>destination.Equals(c.IP))) throw new Exception("Esse IP já pertence a uma interface local.");
        }
        if(!r.dhcp && r.gateway!=null)Gateway.Validate(r.address,r.prefix,r.gateway);
        if(r.sdkNetwork)return CameraInit.NetworkByMac(r,link,endpoint);
        if(!r.dhcp && r.address!=r.previous && r.address!=endpoint.Host && MacVerification.Resolve(link,r.address)!="")
            throw new Exception("O IP de destino respondeu ao ARP. Atualize o mapa e escolha outro endereço.");
        string mac=MacVerification.Normalize(r.mac);
        if(mac=="" && r.previous==endpoint.Host)mac=MacVerification.Resolve(link,endpoint.Host);
        if(!r.dhcp && r.mode!="web" && r.gateway!=null && mac=="")throw new Exception("A interface deve informar o MAC para gravar o gateway ONVIF após a troca de IP.");
        r.mac=mac;
        bool reboot=false, uncertain=false;
        string outcome="Configuração aceita.";
        try {
        if (r.mode=="web") WebCamera.Apply(link.IP,endpoint,account,r.token,r.dhcp,r.address,r.prefix,r.gateway,()=>r.phase="sending");
        else {
            var settings=Net.Settings(r.token,r.dhcp,r.address,r.prefix);
            r.phase="sending";
            var response=Net.Call(link.IP,endpoint,r.user,r.password,settings);
            reboot=(bool)response.Element(Net.D+"RebootNeeded");
        }
        } catch(WebException e){
            if(e.Response!=null || (e.Status!=WebExceptionStatus.Timeout && e.Status!=WebExceptionStatus.ConnectionClosed && e.Status!=WebExceptionStatus.ReceiveFailure))throw;
            uncertain=true;outcome="Sem confirmação de recebimento pela câmera.";
        } catch(System.IO.IOException){uncertain=true;outcome="Conexão interrompida durante a alteração.";}
        return new {uncertain,reboot=reboot,mac=mac,message=outcome};
    }

    public static int Run(string argument) {
        CameraInit.EmbeddedRoot=argument;
        var utf8 = new UTF8Encoding(false);
        Console.SetIn(new System.IO.StreamReader(Console.OpenStandardInput(), utf8));
        Console.SetOut(new System.IO.StreamWriter(Console.OpenStandardOutput(), utf8) { AutoFlush = true });
        var json=new JavaScriptSerializer();
        string line;
        while ((line=Console.ReadLine())!=null) {
            object result;
            Request r=null;
            try {r=json.Deserialize<Request>(line);result=new {ok=true,data=Execute(r)};}
            catch(Exception ex) {result=new {ok=false,error=ex.Message,phase=r==null?"before_send":r.phase,mac=r==null?null:r.mac};}
            Console.WriteLine(json.Serialize(result));Console.Out.Flush();
        }
        return 0;
    }
}









