using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Net;
using System.Text.RegularExpressions;

internal sealed class EncoderValues {
    public string codec, size;
    public decimal fps;
    public int rate;
    public bool Same(EncoderValues v){
        return v!=null && codec==v.codec && size==v.size && fps==v.fps && rate==v.rate;
    }
}

internal sealed class EncoderProfile {
    public EncoderValues current;
    public string[] codecs, sizes;
    public int maxFps, minRate, maxRate;
    public string control;
    static readonly CultureInfo Inv=CultureInfo.InvariantCulture;
    static int Num(string value){
        int n;return Int32.TryParse(value,NumberStyles.None,Inv,out n)?n:0;
    }
    static string Resolution(string label){
        string v=label.Trim().ToUpperInvariant();
        switch(v){
            case "1080P":return "1920x1080";
            case "720P":return "1280x720";
            case "VGA":return "640x480";
            case "4K":case "2160P":return "3840x2160";
        }
        return Regex.IsMatch(v,@"^[1-9][0-9]{1,4}X[1-9][0-9]{1,4}$")?v.ToLowerInvariant():"";
    }
    internal static string Prefix(int stream){
        if(stream!=0 && stream!=1)throw new Exception("Fluxo inválido.");
        return stream==0?"MainFormat[0]":"ExtraFormat[0]";
    }
    internal static EncoderProfile Read(string config,string caps,int stream){
        string path=Prefix(stream);
        string key="table.Encode[0]."+path;
        Func<string,string> val=k=>WebCamera.Field(config,key+".Video."+k);
        Func<string,string> cap=k=>WebCamera.Field(caps,"caps[0]."+path+".Video."+k);
        string enable=WebCamera.Field(config,key+".VideoEnable");
        if(enable!="true" && enable!="1")throw new Exception("Fluxo desativado ou indisponível.");
        var codec=val("Compression").ToUpperInvariant();
        int width=Num(val("Width")),height=Num(val("Height")),rate=Num(val("BitRate"));
        decimal fps;
        if(!Regex.IsMatch(codec,@"^[A-Z0-9.]{2,16}$")||width==0||height==0||rate==0||
           !Decimal.TryParse(val("FPS"),NumberStyles.AllowDecimalPoint,Inv,out fps)||fps<=0)
            throw new Exception("Parâmetros do fluxo incompletos.");
        int min=Num(cap("CustomBitRateRange[0]")),max=Num(cap("CustomBitRateRange[1]"));
        if(min==0||max<min){min=Num(WebCamera.Field(caps,"caps[0].BitRateRange[0]"));max=Num(WebCamera.Field(caps,"caps[0].BitRateRange[1]"));}
        return new EncoderProfile {
            current=new EncoderValues{codec=codec,size=width+"x"+height,fps=fps,rate=rate},
            control=val("BitRateControl")=="CBR"?"CBR":val("BitRateControl")=="VBR"?"VBR":"—",
            codecs=cap("CompressionTypes").Split(',').Select(c=>c.Trim().ToUpperInvariant()).Where(c=>c=="H.264"||c=="H.265").Distinct().ToArray(),
            sizes=cap("ResolutionTypes").Split(',').Select(Resolution).Where(c=>c!="").Distinct().ToArray(),
            maxFps=Num(cap("FPSMax")),minRate=min,maxRate=max
        };
    }
    internal string Changes(int stream,EncoderValues before,EncoderValues next){
        if(!current.Same(before))throw new Exception("O fluxo mudou desde a revisão. Consulte novamente.");
        if(next==null||current.Same(next))throw new Exception("Nenhuma mudança solicitada.");
        var values=new List<string>();
        string root="Encode[0]."+Prefix(stream)+".Video.";
        if(current.codec!=next.codec){
            if(!codecs.Contains(next.codec))throw new Exception("Codec incompatível.");
            values.Add(root+"Compression="+next.codec);
        }
        if(current.size!=next.size){
            if(!sizes.Contains(next.size))throw new Exception("Resolução incompatível.");
            var dims=next.size.Split('x');
            values.Add(root+"Width="+dims[0]);values.Add(root+"Height="+dims[1]);
        }
        if(current.fps!=next.fps){
            if(next.fps<1||next.fps>maxFps||next.fps!=Decimal.Truncate(next.fps))throw new Exception("FPS incompatível.");
            values.Add(root+"FPS="+next.fps.ToString(Inv));
        }
        if(current.rate!=next.rate){
            if(minRate<1||next.rate<minRate||next.rate>maxRate)throw new Exception("Bitrate incompatível.");
            values.Add(root+"BitRate="+next.rate.ToString(Inv));
        }
        return "action=setConfig&"+String.Join("&",values);
    }
}
internal static partial class WebCamera {
    internal static object Encoder(IPAddress local,Uri endpoint,Request r){
        if(r.mode!="web" || r.previous!=endpoint.Host || String.IsNullOrEmpty(r.password)||String.IsNullOrWhiteSpace(r.serial))
            throw new Exception("Confira endereço, série e conta do painel.");
        EncoderProfile.Prefix(r.stream);
        var login=new NetworkCredential(r.user,r.password);
        bool auth=false;
        string info=Request(local,endpoint,login,"action=getSystemInfo","magicBox",()=>auth=true);
        if(!auth||!String.Equals(Field(info,"serialNumber"),r.serial.Trim(),StringComparison.OrdinalIgnoreCase))
            throw new Exception("Acesso ou série não confirmados.");
        string caps;
        try{caps=Request(local,endpoint,login,"action=getConfigCaps&channel=1","encode");}
        catch(InvalidCgiParameter){caps=Request(local,endpoint,login,"action=getConfigCaps","encode");}
        Func<EncoderProfile> read=()=>EncoderProfile.Read(Request(local,endpoint,login,"action=getConfig&name=Encode"),caps,r.stream);
        var profile=read();
        if(r.op=="encoder_review")return new {ip=r.previous,serial=r.serial,stream=r.stream,profile};
        if(r.op!="encoder_apply")throw new Exception("Operação inválida.");
        string query=profile.Changes(r.stream,r.encoderBefore,r.encoderNext);
        r.phase="sending";
        try{
            var answer=Request(local,endpoint,login,query);
            r.phase="readback";
            var actual=read();
            return new {ip=r.previous,serial=r.serial,stream=r.stream,profile=actual,confirmed=actual.current.Same(r.encoderNext),accepted=answer=="OK"};
        }catch{throw new Exception("Sem confirmação após envio. Consulte o fluxo antes de repetir.");}
    }
}

