using System;
using System.Globalization;
using System.Xml.Linq;
using System.Net;
using System.Text.RegularExpressions;

internal sealed class NtpSettings {
    public bool enabled;
    public string server;
    public int port, minutes;

    internal static NtpSettings Parse(string text) {
        string flag=WebCamera.Field(text,"table.NTP.Enable").ToLowerInvariant();
        var settings=new NtpSettings{enabled=flag=="true" || flag=="1",server=WebCamera.Field(text,"table.NTP.Address")};
        if((flag!="true" && flag!="false" && flag!="1" && flag!="0") ||
           !Int32.TryParse(WebCamera.Field(text,"table.NTP.Port"),out settings.port) ||
           !Int32.TryParse(WebCamera.Field(text,"table.NTP.UpdatePeriod"),out settings.minutes))
            throw new Exception("Dados NTP incompletos. Confira a compatibilidade CGI do modelo.");
        return settings;
    }
    internal bool Same(NtpSettings other) {
        return other!=null && enabled==other.enabled && port==other.port && minutes==other.minutes &&
            String.Equals(server,other.server,StringComparison.OrdinalIgnoreCase);
    }
    internal string Query() {
        if(String.IsNullOrEmpty(server) || server.Length>253 || !Regex.IsMatch(server,@"\A[a-zA-Z0-9.-]+\z") ||
           (Uri.CheckHostName(server)!=UriHostNameType.IPv4 && Uri.CheckHostName(server)!=UriHostNameType.Dns) ||
           port<1 || port>65535 || minutes<1 || minutes>65535)
            throw new Exception("Revise servidor IPv4 ou DNS, porta e intervalo NTP em minutos.");
        return "action=setConfig&NTP.Enable="+(enabled?"true":"false")+"&NTP.Address="+Uri.EscapeDataString(server)+
            "&NTP.Port="+port+"&NTP.UpdatePeriod="+minutes;
    }
}

internal static partial class WebCamera {
    internal static string Field(string text,string key) {
        var m=Regex.Match(text,@"(?im)^[ \t]*"+Regex.Escape(key)+@"[ \t]*=[ \t]*([^\r\n]*)");
        return m.Success?m.Groups[1].Value.Trim():"";
    }
    internal static DateTime LocalClock(string text) {
        DateTime value;
        if(!DateTime.TryParseExact(Field(text,"result"),"yyyy-M-d H:m:s",CultureInfo.InvariantCulture,DateTimeStyles.None,out value))
            throw new Exception("A câmera não informou a hora local pelo CGI.");
        return value;
    }
    internal static XElement BackupIdentity(IPAddress local,Uri endpoint,Request r){
        var login=new NetworkCredential(r.user,r.password);
        bool authenticated=false;
        var info=Request(local,endpoint,login,"action=getSystemInfo","magicBox",()=>authenticated=true);
        if(!authenticated)throw new Exception("O painel não confirmou a autenticação CGI.");
        var fw=Request(local,endpoint,login,"action=getSoftwareVersion","magicBox");
        var version=Field(fw,"version");
        if(version=="")throw new Exception("O painel não informou a versão do firmware.");
        return new XElement("Device",
            new XElement(Net.D+"Model",Field(info,"deviceType")),
            new XElement(Net.D+"SerialNumber",Field(info,"serialNumber")),
            new XElement(Net.D+"HardwareId",Field(info,"hardwareVersion")),
            new XElement(Net.D+"FirmwareVersion",version));
    }
    internal static object SystemAction(IPAddress local,Uri endpoint,Request r) {
        if(String.IsNullOrEmpty(r.password) || r.previous!=endpoint.Host)
            throw new Exception("Confira o endereço da câmera e o acesso ao painel.");
        var login=new NetworkCredential(r.user,r.password);
        bool authenticated=false;
        var info=Request(local,endpoint,login,"action=getSystemInfo","magicBox",()=>authenticated=true);
        string serial=Field(info,"serialNumber"),model=Field(info,"deviceType");
        bool review=r.op=="maintenance_identity" || r.op=="clock_review" || r.op=="ntp_review";
        if(!authenticated || serial=="" || (!review && String.IsNullOrWhiteSpace(r.serial)) ||
           (!String.IsNullOrWhiteSpace(r.serial) && !serial.Equals(r.serial.Trim(),StringComparison.OrdinalIgnoreCase)))
            throw new Exception("O painel não confirmou o acesso e a série esperada. Confira o equipamento e a compatibilidade CGI.");
        if((r.op=="reboot" || (r.op=="maintenance_identity" && r.rebootReview)) && global::Request.RiskModel(model)){
            var firmware=Field(Request(local,endpoint,login,"action=getSoftwareVersion","magicBox"),"version");
            global::Request.CheckRestart(model,firmware);
            if(r.op=="maintenance_identity")return new {ip=endpoint.Host,model,serial,firmware};
        }
        if(r.op=="maintenance_identity")return new {ip=endpoint.Host,model,serial};
        Action<string,string> write=(service,query)=>{
            try {
                r.phase="sending";
                if(Request(local,endpoint,login,query,service)!="OK")throw new Exception("Resposta diferente de OK.");
                r.phase="readback";
            } catch(Exception e) {
                throw new Exception("Operação CGI sem confirmação. Verifique o estado antes de repetir. "+e.Message);
            }
        };
        if(r.op=="reboot"){
            write("magicBox","action=reboot");
            return new {message="Reinício aceito pelo painel. Aguarde o retorno da câmera."};
        }
        Func<NtpSettings> read=()=>NtpSettings.Parse(Request(local,endpoint,login,"action=getConfig&name=NTP"));
        var current=read();
        Func<DateTime> clock=()=>LocalClock(Request(local,endpoint,login,"action=getCurrentTime","global"));
        Func<double?> difference=()=>{try{return Math.Round((clock()-DateTime.Now).TotalSeconds,1);}catch(Exception){return null;}};
        if(r.op=="ntp_review"){
            var delta=difference();
            return new {ip=endpoint.Host,model,serial,ntp=current,clock="Diferença local para o PC "+(delta.HasValue?delta+" s":"indisponível")+". Confira os fusos. Sincronismo com o servidor não comprovado."};
        }
        if(r.op=="ntp_apply"){
            if(!current.Same(r.originalNtp) || r.ntp==null)
                throw new Exception("O NTP mudou desde a consulta. Consulte novamente.");
            if(current.Same(r.ntp))throw new Exception("Nenhuma alteração de NTP.");
            var before=difference();
            write("configManager",r.ntp.Query());
            try {
                if(!r.ntp.Same(read()))throw new Exception("Os parâmetros lidos divergem da solicitação.");
            } catch(Exception e){throw new Exception("NTP enviado, confirmação pendente. Consulte novamente. "+e.Message);}
            return new {beforeSeconds=before,afterSeconds=difference(),basis="Hora local · CGI",message=r.ntp.enabled?"NTP habilitado. Configuração confirmada por releitura. Sincronismo com o servidor não comprovado.":"NTP desabilitado por solicitação. Configuração confirmada por releitura."};
        }
        var observed=clock();
        var offset=(observed-DateTime.Now).TotalSeconds;
        if(r.op=="clock_review")return new {ip=endpoint.Host,model,serial,ntpActive=current.enabled,
            clock="Hora local da câmera: "+observed.ToString("yyyy-MM-dd HH:mm:ss")+" · Diferença para o PC: "+
            Math.Round((observed-DateTime.Now).TotalSeconds)+" s · NTP "+(current.enabled?"ativo":"inativo")};
        if(r.op!="sync_clock" || current.enabled)
            throw new Exception("Sincronismo manual bloqueado. Confira o modo NTP da câmera.");
        write("global","action=setCurrentTime&time="+Uri.EscapeDataString(DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss",CultureInfo.InvariantCulture)));
        try {
            var actual=clock();
            var after=(actual-DateTime.Now).TotalSeconds;
            if(Math.Abs(after)>5)throw new Exception("Diferença local antes "+Math.Round(offset)+" s, depois "+Math.Round(after)+" s. Confira os fusos.");
            return new {beforeSeconds=Math.Round(offset,1),afterSeconds=Math.Round(after,1),basis="Hora local · CGI",message="Hora local confirmada por releitura. Diferença antes "+Math.Round(offset)+" s, depois "+Math.Round(after)+" s."};
        }catch(Exception e){throw new Exception("Hora enviada, confirmação pendente. "+e.Message);}
    }
}
