using System;
using System.IO;
using System.Net;
using System.Text;
using System.Security.Cryptography;
using System.Web.Script.Serialization;
using Map=System.Collections.Generic.Dictionary<string,object>;

// One short-lived Web5 session per review or execution. Never replay a reboot.
internal sealed partial class RpcRestart {
    readonly Uri endpoint;
    readonly IPAddress local;
    readonly CookieContainer cookies=new CookieContainer();
    readonly JavaScriptSerializer codec=new JavaScriptSerializer { MaxJsonLength=262144, RecursionLimit=32 };
    int id;
    object session;
    RpcRestart(Uri endpoint,IPAddress local){this.endpoint=endpoint;this.local=local;}
    static object Get(Map m,string key){object v;return m!=null&&m.TryGetValue(key,out v)?v:null;}
    static string Text(Map m,string key){return (Get(m,key) as string??"").Trim();}
    static bool Token(object v){
        return (v is int || v is long) ? Convert.ToInt64(v)>0 :
            v is string && ((string)v).Trim().Length>0 && ((string)v).Length<=256 && (string)v!="0";
    }
    Map Call(string method,object args=null,object instance=null){
        bool login=method=="global.login";
        var data=new Map{{"method",method},{"params",args},{"id",++id}};
        if(session!=null)data["session"]=session;
        if(instance!=null)data["object"]=instance;
        var req=(HttpWebRequest)WebRequest.Create(new Uri(endpoint,login?"/RPC2_Login":"/RPC2"));
        req.Method="POST";req.Proxy=null;req.AllowAutoRedirect=false;req.KeepAlive=false;
        req.Timeout=req.ReadWriteTimeout=6000;
        req.ContentType="application/json";req.CookieContainer=cookies;
        req.ServicePoint.BindIPEndPointDelegate=delegate{return new IPEndPoint(local,0);};
        var bytes=Encoding.UTF8.GetBytes(codec.Serialize(data));
        req.ContentLength=bytes.Length;
        try{
            using(var stream=req.GetRequestStream())stream.Write(bytes,0,bytes.Length);
            using(var res=(HttpWebResponse)req.GetResponse()){
                if(res.StatusCode!=HttpStatusCode.OK || res.ContentLength>262144)throw new InvalidDataException();
                using(var reader=new StreamReader(res.GetResponseStream(),Encoding.UTF8)){
                    var buf=new char[262145];
                    int size=reader.ReadBlock(buf,0,buf.Length);
                    if(size>=buf.Length)throw new InvalidDataException();
                    var reply=codec.DeserializeObject(new string(buf,0,size)) as Map;
                    if(!Equals(Get(reply,"id"),id))throw new InvalidDataException();
                    if(!login && Get(reply,"session")!=null && !Equals(Get(reply,"session"),session))throw new InvalidDataException();
                    return reply;
                }
            }
        }catch(WebException e){
            if(e.Response!=null)e.Response.Dispose();
            throw new Exception("O painel não respondeu à consulta JSON-RPC. Confira a conexão e o suporte do modelo.");
        }catch(Exception){throw new Exception("Resposta JSON-RPC inválida ou incompleta.");}
        finally{Array.Clear(bytes,0,bytes.Length);}
    }
    static string Digest(string value,int bits){
        using(HashAlgorithm hash=bits==512?(HashAlgorithm)SHA512.Create():bits==256?(HashAlgorithm)SHA256.Create():MD5.Create()){
            var bytes=Encoding.UTF8.GetBytes(value);
            try{
                string hex=BitConverter.ToString(hash.ComputeHash(bytes)).Replace("-","");
                return bits==128?hex:hex.ToLowerInvariant();
            }finally{Array.Clear(bytes,0,bytes.Length);}
        }
    }
    static Map Proof(string user,string password,Map challenge){
        string realm=Text(challenge,"realm"),random=Text(challenge,"random");
        if(realm==""||random=="")throw new Exception("Desafio de autenticação JSON-RPC ausente.");
        var args=new Map{{"userName",user},{"clientType","Web5.0"}};
        var types=Get(challenge,"authorityType") as object[];
        if(types!=null){
            foreach(int bits in new[]{512,256}){
                foreach(var value in types){
                    string type=value as string;
                    if(type==null||!type.EndsWith(bits.ToString(),StringComparison.Ordinal))continue;
                    var options=Get(challenge,"qop") as object[];
                    if(Get(challenge,"qop")!=null && (options==null||!Array.Exists(options,x=>Equals(x,"auth"))))
                        throw new Exception("Método de autenticação do painel incompatível.");
                    var entropy=new byte[16];
                    using(var generator=RandomNumberGenerator.Create())generator.GetBytes(entropy);
                    string nonce=BitConverter.ToString(entropy).Replace("-","").ToLowerInvariant();
                    args["authorityType"]=type;args["cnonce"]=nonce;args["nc"]="00000001";
                    args["request-uri"]="/";args["qop"]="auth";
                    if(Get(challenge,"opaque")!=null)args["opaque"]=challenge["opaque"];
                    args["password"]=Digest(Digest(user+":"+realm+":"+password,bits)+":"+random+
                        ":00000001:"+nonce+":auth:"+Digest("global.login():/",bits),bits);
                    return args;
                }
            }
            if(Array.Exists(types,x=>(x as string??"").EndsWith("SM3",StringComparison.OrdinalIgnoreCase)))
                throw new Exception("O painel requer SM3. Reinício não enviado.");
        }
        string encryption=Text(challenge,"encryption");
        if(encryption!="Default" && encryption!="MD5")throw new Exception("Autenticação JSON-RPC não suportada. Reinício não enviado.");
        args["realm"]=realm;args["random"]=random;args["authorityType"]=encryption;args["passwordType"]="Default";
        args["password"]=Digest(user+":"+random+":"+Digest(user+":"+realm+":"+password,128),128);
        return args;
    }
    void Login(Request r){
        var challenge=Call("global.login",new {userName=r.user,password="",clientType="Web5.0"});
        session=Get(challenge,"session");
        if(!Equals(Get(challenge,"result"),false)||!Token(session)||Get(challenge,"params")==null)
            throw new Exception("O painel não forneceu uma sessão JSON-RPC válida. Confira a conta e a compatibilidade.");
        var reply=Call("global.login",Proof(r.user,r.password,Get(challenge,"params") as Map));
        if(!Equals(Get(reply,"result"),true)||Get(reply,"error")!=null||!Token(Get(reply,"session")))
            throw new Exception("Acesso JSON-RPC recusado. Confira a conta do painel e a permissão de manutenção.");
        session=reply["session"];
    }
    Map Info(string method){
        var reply=Call(method);
        if(!Equals(Get(reply,"result"),true)||Get(reply,"error")!=null || !(Get(reply,"params") is Map))
            throw new Exception("O painel não confirmou a identificação via JSON-RPC.");
        return (Map)reply["params"];
    }
    internal static object Execute(Request r,IPAddress local,Uri endpoint){
        bool review=r.op=="maintenance_identity"&&r.rebootReview;
        if((!review && r.op!="reboot")||r.previous!=endpoint.Host||r.mode!="web"||string.IsNullOrEmpty(r.password))
            throw new Exception("Confira o equipamento e as credenciais de reinício.");
        var rpc=new RpcRestart(endpoint,local);
        rpc.Login(r);
        try{
            var info=rpc.Info("magicBox.getSystemInfo");
            string serial=Text(info,"serialNumber"),model=Text(info,"deviceType");
            if(serial=="")serial=Text(rpc.Info("magicBox.getSerialNo"),"sn");
            if(model=="")model=Text(rpc.Info("magicBox.getDeviceType"),"type");
            if(serial==""||model==""||(!review && String.IsNullOrWhiteSpace(r.serial))||
               (!String.IsNullOrWhiteSpace(r.serial)&&!serial.Equals(r.serial.Trim(),StringComparison.OrdinalIgnoreCase)))
                throw new Exception("Série ou modelo não confirmado. Repita a descoberta.");
            var version=rpc.Info("magicBox.getSoftwareVersion");
            string firmware=Text(version,"version");
            if(firmware=="" && Get(version,"version") is Map)firmware=Text((Map)version["version"],"Version");
            if(firmware=="")firmware=Text(version,"Version");
            if(review)return new {ip=endpoint.Host,serial,model,firmware};
            var factory=rpc.Call("magicBox.factory.instance");
            object instance=Get(factory,"result");
            if(!Token(instance)||Get(factory,"error")!=null)
                throw new Exception("O painel não criou a instância MagicBox. Reinício não enviado.");
            r.phase="sending";
            try{
                var reply=rpc.Call("magicBox.reboot",null,instance);
                if(!Equals(Get(reply,"result"),true)||Get(reply,"error")!=null)throw new InvalidDataException();
            }catch(Exception){throw new Exception("Reinício JSON-RPC sem confirmação. Confira o retorno antes de repetir.");}
            r.phase="readback";
            return new {message="Reinício aceito pelo painel via JSON-RPC. Aguarde o retorno."};
        }finally{
            if(r.phase=="before_send")try{rpc.Call("global.logout");}catch(Exception){}
        }
    }
    // The camera clock is authoritative. Never substitute the PC clock or an older file.
    const string ClockFormat="yyyy-MM-dd HH:mm:ss";
    static readonly System.Globalization.CultureInfo Inv=System.Globalization.CultureInfo.InvariantCulture;
    static DateTime ParseTime(string value){
        DateTime t;
        return DateTime.TryParseExact(value,ClockFormat,Inv,System.Globalization.DateTimeStyles.None,out t)?t:DateTime.MinValue;
    }
    static string Stamp(DateTime value){return value.ToString(ClockFormat,Inv);}
    Map MediaQuery(string method,object args,object handle){
        var response=Call(method,args,handle);
        if(!Equals(Get(response,"result"),true)||Get(response,"error")!=null)throw new InvalidDataException();
        return Get(response,"params") as Map;
    }
    object MediaHandle(string method){
        var reply=Call(method);
        object handle=Get(reply,"result");
        if(!Token(handle)||Get(reply,"error")!=null)throw new InvalidDataException();
        return handle;
    }
    void ReleaseMedia(string method,object handle){
        try{Call(method,null,handle);}catch{}
    }
    string Card(){
        object st=MediaHandle("storage.factory.instance");
        try{
            var list=Get(MediaQuery("storage.getDeviceAllInfo",null,st),"info") as object[];
            if(list==null)throw new InvalidDataException();
            foreach(var item in list){
                var dev=item as Map;string name=Text(dev,"Name");
                if(!System.Text.RegularExpressions.Regex.IsMatch(name,@"^/dev/mmc[0-9]+$"))continue;
                var parts=Get(dev,"Detail") as object[];
                if(Text(dev,"State")!="Success"||parts==null)return "error";
                foreach(var part in parts){
                    var p=part as Map;
                    if(Text(p,"Type")=="ReadWrite" && Equals(Get(p,"IsError"),false) &&
                       !Equals(Get(p,"IsFsChecking"),true))return name.Substring(5);
                }
                return "error";
            }
            return "";
        }finally{ReleaseMedia("storage.destroy",st);}
    }
    internal sealed class Segment {
        internal string path;
        internal DateTime start,end;
        internal long bytes;
    }
    internal static Segment Latest(object[] files,string card,DateTime now){
        Segment latest=null;
        foreach(var item in files){
            var f=item as Map;
            var path=Text(f,"FilePath");
            if(!path.StartsWith("/mnt/dvr/"+card+"p",StringComparison.Ordinal) ||
               Text(f,"VideoStream")!="Main" || !Equals(Get(f,"Channel"),0))continue;
            long bytes;
            var start=ParseTime(Text(f,"StartTime"));var end=ParseTime(Text(f,"EndTime"));
            if(!Int64.TryParse(Convert.ToString(Get(f,"Length"),Inv),out bytes)||bytes<=0||
               start==DateTime.MinValue||end<=start||end>now||end<now.AddSeconds(-100))continue;
            if(latest==null||end>latest.end)latest=new Segment{start=start,end=end,bytes=bytes,path=path};
        }
        return latest;
    }
    Segment Index(string card,DateTime now){
        object obj=MediaHandle("mediaFileFind.factory.create");
        try{
            var condition=new {Channel=0,StartTime=Stamp(now.AddMinutes(-2)),EndTime=Stamp(now),Types=new[]{"dav"}};
            MediaQuery("mediaFileFind.findFile",new {condition},obj);
            var data=MediaQuery("mediaFileFind.findNextFile",new {count=100},obj);
            return Latest(Get(data,"infos") as object[]??new object[0],card,now);
        }finally{ReleaseMedia("mediaFileFind.close",obj);ReleaseMedia("mediaFileFind.destroy",obj);}
    }
    internal static bool Advanced(Segment a,Segment b,DateTime first){
        if(b==null || b.end<=first.AddSeconds(-2))return false;
        if(a==null)return b.start>=first.AddSeconds(-2) && b.end>b.start;
        if(b.end<=a.end)return false;
        return b.start==a.start ? b.bytes>a.bytes : b.start>=a.end && b.start>first.AddSeconds(-100);
    }
    internal static object MediaCheck(Request r,IPAddress local,Uri endpoint){
        if(r.op!="media_check"||r.mode!="web"||r.previous!=endpoint.Host||String.IsNullOrWhiteSpace(r.serial))
            throw new Exception("Identidade ausente para conferir gravações.");
        var rpc=new RpcRestart(endpoint,local);
        rpc.Login(r);
        try{
            string sn=Text(rpc.Info("magicBox.getSystemInfo"),"serialNumber");
            if(sn=="")sn=Text(rpc.Info("magicBox.getSerialNo"),"sn");
            if(!String.Equals(sn,r.serial,StringComparison.OrdinalIgnoreCase))
                throw new Exception("A série mudou antes da verificação de mídia.");
            string card;
            try{card=rpc.Card();}catch{return CameraInit.StorageFallback(r);}
            if(card==""||card=="error")return new {ip=r.previous,card=card==""?"absent":"error"};
            try{
                var first=ParseTime(Text(rpc.Info("global.getCurrentTime"),"time"));
                if(first==DateTime.MinValue)throw new InvalidDataException();
                var a=rpc.Index(card,first);
                System.Threading.Thread.Sleep(28000);
                var now=ParseTime(Text(rpc.Info("global.getCurrentTime"),"time"));
                if((now-first).TotalSeconds<20||(now-first).TotalSeconds>60)throw new InvalidDataException();
                var b=rpc.Index(card,now);
                bool advanced=Advanced(a,b,first);
                if(!advanced)return new {ip=r.previous,card="pending",cameraTime=Stamp(now)};
                // Request only footage from the stable period and inside the indexed segment.
                var start=b.end.AddSeconds(-14);
                if(start<b.start)start=b.start;
                if((b.end-start).TotalSeconds<5)return new {ip=r.previous,card="short",cameraTime=Stamp(now),until=Stamp(b.end)};
                return new {ip=r.previous,card="growing",cameraTime=Stamp(now),until=Stamp(b.end),bytes=b.bytes,
                    from=start.ToString("yyyy_MM_dd_HH_mm_ss",Inv),to=b.end.ToString("yyyy_MM_dd_HH_mm_ss",Inv)};
            }catch{return new {ip=r.previous,card="unavailable"};}
        }finally{rpc.ReleaseMedia("global.logout",null);}
    }
    static string Schedule(Map table) {
        object enabled=Get(table,"AutoRebootEnable");
        if(Equals(enabled,false))return "Desativado";
        if(!Equals(enabled,true))return "Estado indisponível";
        object day=Get(table,"AutoRebootDay"), hour=Get(table,"AutoRebootHour"), minute=Get(table,"AutoRebootMinute");
        if(!(hour is int)||!(minute is int)||(int)hour<0||(int)hour>23||(int)minute<0||(int)minute>59)
            return "Ativado · horário não informado";
        string label=day is int ? "dia "+((int)day).ToString(Inv)+" (código da câmera)" : "dia indisponível";
        return String.Format(Inv,"Ativado · {0:00}:{1:00} · {2}",hour,minute,label);
    }
    static string EventNote(Map item){
        var d=Get(item,"Detail") as Map;
        switch(Text(item,"Type")){
        case "StartUp":
            switch(Text(d,"Flag")){
            case "ExitPowerFail":return "Saída anterior marcada como perda de energia (ExitPowerFail)";
            case "ExitNormal":return "Saída anterior normal (ExitNormal)";
            case "ExitAbnormal":return "Saída anterior anormal (ExitAbnormal)";
            }break;
        case "Storage.HotPlug":
            switch(Text(d,"Action")){
            case "HotPlugAdd":return "Armazenamento detectado";
            case "HotPlugRemove":return "Armazenamento removido";
            }break;
        case "Abort":
            DateTime t=ParseTime(Text(d,"Time"));
            if(t!=DateTime.MinValue)return "Interrupção referenciada em "+Stamp(t);
            break;
        }
        return "";
    }
    internal static object Timeline(Request r,IPAddress local,Uri endpoint){
        if(r.mode!="web"||r.previous!=endpoint.Host||String.IsNullOrWhiteSpace(r.serial)||
            (r.eventHours!=1 && r.eventHours!=24 && r.eventHours!=168))throw new Exception("Confira equipamento e período.");
        var rpc=new RpcRestart(endpoint,local);
        rpc.Login(r);
        try{
            string sn=Text(rpc.Info("magicBox.getSystemInfo"),"serialNumber");
            if(sn=="")sn=Text(rpc.Info("magicBox.getSerialNo"),"sn");
            if(!String.Equals(sn,r.serial,StringComparison.OrdinalIgnoreCase))throw new Exception("Série divergente.");
            string schedule="Consulta indisponível";
            try{schedule=Schedule(Get(rpc.MediaQuery("configManager.getConfig",new {name="AutoMaintain"},null),"table") as Map);}catch{}
            var events=new System.Collections.Generic.List<object>();
            bool logs=false,limited=false;
            string clock="",pc="",since="",localSince="",clockWarning="";
            object obj=null,token=null;
            try{
                DateTime now=ParseTime(Text(rpc.Info("global.getCurrentTime"),"time"));
                DateTime here=DateTime.Now;
                if(now.Year<2000)throw new InvalidDataException();
                var start=now.AddHours(-r.eventHours);
                clockWarning=global::Request.ClockNotice((now-here).TotalSeconds);
                since=Stamp(start);clock=Stamp(now);pc=Stamp(here);localSince=Stamp(here.AddHours(-r.eventHours));
                obj=rpc.MediaHandle("log.factory.instance");
                var condition=new Map{{"StartTime",since},{"EndTime",clock}};
                if(!r.allEvents)condition["Types"]=new[]{"StartUp","Reboot","Abort","Storage.HotPlug","SetCurrentTime","ExitPowerFail","ShutDown"};
                token=Get(rpc.MediaQuery("log.startFind",new {condition},obj),"token");
                if(!Token(token) && !Equals(token,0))throw new InvalidDataException();
                for(int offset=0;offset<200;){
                    var page=rpc.MediaQuery("log.doFind",new {token,beginNum=offset,count=50},obj);
                    var items=Get(page,"items") as object[];
                    if(items==null||items.Length>50||!Equals(Get(page,"found"),items.Length))throw new InvalidDataException();
                    foreach(var entry in items){
                        var item=entry as Map;
                        var when=ParseTime(Text(item,"Time"));
                        string kind=Text(item,"Type");
                        if(when<start||when>now||!System.Text.RegularExpressions.Regex.IsMatch(kind,@"^[A-Za-z0-9_. -]{1,64}$")){limited=true;continue;}
                        events.Add(new {time=Stamp(when),pcTime=Stamp(here.Add(when-now)),kind,note=EventNote(item)});
                    }
                    offset+=items.Length;
                    if(items.Length<50)break;
                    if(offset>=200)limited=true;
                }
                logs=true;
            }catch{limited=events.Count>0;}
            finally{
                if(obj!=null){
                    if(token!=null)try{rpc.Call("log.stopFind",new {token},obj);}catch{}
                    rpc.ReleaseMedia("log.destroy",obj);
                }
            }
            return new {ip=r.previous,clock,pc,clockWarning,since,localSince,schedule,logs,limited,events};
        }finally{rpc.ReleaseMedia("global.logout",null);}
    }
}
