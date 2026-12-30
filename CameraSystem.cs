using System;
using System.IO;
using System.Net;
using System.Xml.Linq;

internal static class CameraSystem {
    static XElement ReadClock(IPAddress local, Uri endpoint, Request r, bool withToken) {
        var reply=Net.Call(local,endpoint,r.user,r.password,new XElement(Net.D+"GetSystemDateAndTime"),TimeSpan.Zero,withToken);
        var clock=reply.Element(Net.D+"SystemDateAndTime");
        if(clock==null)throw new Exception("A câmera não informou a data e a hora.");
        return clock;
    }
    static XElement Clock(IPAddress local,Uri endpoint,Request r) {
        try{return ReadClock(local,endpoint,r,false);}
        catch(Exception){return ReadClock(local,endpoint,r,true);}
    }
    static DateTime Utc(XElement clock) {
        var utc=clock.Element(Net.T+"UTCDateTime");
        if(utc==null)throw new Exception("A câmera não informou o horário UTC.");
        var date=utc.Element(Net.T+"Date");var time=utc.Element(Net.T+"Time");
        if(date==null || time==null)throw new Exception("Data ou hora UTC incompleta.");
        return new DateTime((int)date.Element(Net.T+"Year"),(int)date.Element(Net.T+"Month"),(int)date.Element(Net.T+"Day"),
            (int)time.Element(Net.T+"Hour"),(int)time.Element(Net.T+"Minute"),(int)time.Element(Net.T+"Second"),DateTimeKind.Utc);
    }
    static XElement SetClock(XElement clock,DateTime now) {
        var t=Net.T;var d=Net.D;
        var zone=clock.Element(t+"TimeZone");var daylight=clock.Element(t+"DaylightSavings");
        if(daylight==null)throw new Exception("O equipamento não informou o ajuste de horário de verão.");
        return new XElement(d+"SetSystemDateAndTime",new XElement(d+"DateTimeType","Manual"),new XElement(d+"DaylightSavings",(bool)daylight),
            zone==null?null:new XElement(d+"TimeZone",zone.Elements()),
            new XElement(d+"UTCDateTime",new XElement(t+"Time",new XElement(t+"Hour",now.Hour),new XElement(t+"Minute",now.Minute),new XElement(t+"Second",now.Second)),
            new XElement(t+"Date",new XElement(t+"Year",now.Year),new XElement(t+"Month",now.Month),new XElement(t+"Day",now.Day))));
    }
    internal static object Execute(IPAddress local,Uri endpoint,Request r) {
        if(string.IsNullOrWhiteSpace(r.user)||string.IsNullOrEmpty(r.password))throw new Exception("Informe a conta ONVIF e a senha.");
        bool reboot=r.op=="reboot";
        XElement clock=reboot?null:Clock(local,endpoint,r);
        DateTime observed=reboot?DateTime.UtcNow:Utc(clock);
        var offset=observed-DateTime.UtcNow;
        var device=Net.Call(local,endpoint,r.user,r.password,new XElement(Net.D+"GetDeviceInformation"),offset);
        string serial=((string)device.Element(Net.D+"SerialNumber")??"").Trim();
        if(serial=="" || (r.op!="clock_review" && string.IsNullOrWhiteSpace(r.serial)) ||
            (!string.IsNullOrWhiteSpace(r.serial) && !string.Equals(serial,r.serial.Trim(),StringComparison.OrdinalIgnoreCase)))
            throw new Exception("Número de série não confirmado. Faça uma nova busca.");
        if(r.op=="clock_review"){
            string mode=(string)clock.Element(Net.T+"DateTimeType");
            return new {ip=endpoint.Host,serial=serial,model=(string)device.Element(Net.D+"Model"),firmware=(string)device.Element(Net.D+"FirmwareVersion"),
                ntpActive=mode!="Manual",clock=Request.ClockNotice(offset.TotalSeconds)+"Hora da câmera: "+observed.ToString("yyyy-MM-dd HH:mm:ss")+" UTC · Diferença para o PC: "+Math.Round(offset.TotalSeconds)+" s · Modo atual: "+mode};
        }
        if(reboot){
            Request.CheckRestart((string)device.Element(Net.D+"Model"),(string)device.Element(Net.D+"FirmwareVersion"));
            r.phase="sending";try{Net.Call(local,endpoint,r.user,r.password,new XElement(Net.D+"SystemReboot"));}
            catch(WebException e){throw new Exception("Reinício sem confirmação. Aguarde e busque a câmera antes de repetir. "+e.Message);}
            catch(IOException){throw new Exception("A conexão encerrou durante o pedido de reinício. Aguarde e busque a câmera.");}
            return new {message="A câmera aceitou o reinício. Aguarde e use Buscar dispositivos para verificar o retorno."};
        }
        string currentMode=(string)clock.Element(Net.T+"DateTimeType");
        if(currentMode!="Manual" && (currentMode!="NTP" || !r.disableNtp))
            throw new Exception("Modo manual não autorizado. Confira o NTP em Manutenção.");
        var payload=SetClock(clock,DateTime.UtcNow);
        r.phase="sending";
        Net.Call(local,endpoint,r.user,r.password,payload,offset);
        r.phase="readback";
        try{
            var updated=Clock(local,endpoint,r);
            if((string)updated.Element(Net.T+"DateTimeType")!="Manual")throw new Exception("Modo manual não confirmado.");
            DateTime actual=Utc(updated);
            double after=(actual-DateTime.UtcNow).TotalSeconds;
            double seconds=Math.Abs(after);
            if(seconds>5)throw new Exception("Diferença UTC antes "+Math.Round(offset.TotalSeconds)+" s, depois "+Math.Round(after)+" s. Fora da tolerância de 5 s.");
            return new {beforeSeconds=Math.Round(offset.TotalSeconds,1),afterSeconds=Math.Round(after,1),basis="UTC",message="Hora manual confirmada por releitura UTC. Diferença antes "+Math.Round(offset.TotalSeconds)+" s, depois "+Math.Round(after)+" s."};
        }catch(Exception e){throw new Exception("A câmera aceitou o ajuste, mas a conferência do horário falhou. "+e.Message);}
    }
}
