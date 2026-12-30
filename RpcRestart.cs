using System;
using System.IO;
using System.Net;
using System.Text;
using System.Security.Cryptography;
using System.Web.Script.Serialization;
using Map=System.Collections.Generic.Dictionary<string,object>;

// One short-lived Web5 session per review or execution. Never replay a reboot.
internal sealed class RpcRestart {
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
}
