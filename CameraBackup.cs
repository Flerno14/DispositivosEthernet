using System;
using System.IO;
using System.Linq;
using System.Net;
using System.Xml.Linq;
using System.Text;
using System.Security.Cryptography;
using System.Threading;
using System.Windows.Forms;

internal static class CameraBackup {
    internal const int Limit=16*1024*1024;
    static readonly byte[] Magic=Encoding.ASCII.GetBytes("DE-CAM-1");
    static string Folder {get{return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"DispositivosEthernet","BackupsCameras");}}
    internal static bool IsProtected(Stream s){
        s.Position=0;
        try{foreach(byte b in Magic)if(s.ReadByte()!=b)return false;return true;}
        finally{s.Position=0;}
    }
    internal static Uri Target(Uri endpoint,string value){
        Uri target;
        if(String.IsNullOrWhiteSpace(value))throw new Exception("O modelo não informou SystemBackupUri para esta conta. Verifique firmware, permissão e suporte ONVIF.");
        if(!Uri.TryCreate(value,UriKind.Absolute,out target)||target.Host!=endpoint.Host||
           (target.Scheme!="https" && (target.Scheme!="http" || endpoint.Scheme=="https"))||
           target.Fragment!="" || target.UserInfo!="" || target.IsLoopback && !endpoint.IsLoopback)
            throw new Exception("Endereço de backup recusado. Confira o IP e o protocolo da câmera.");
        return target;
    }
    static string Field(XElement identity,string key){
        string value=((string)identity.Element(Net.D+key)??"").Trim();
        if(value.Length>256 || value.IndexOfAny(new char[]{'\r','\n','\0'})>=0)throw new Exception("Identificação inválida.");
        return value;
    }
    static XElement Query(Request r,IPAddress local,Uri endpoint,string operation){
        try{return Net.Call(local,endpoint,r.user,r.password,new XElement(Net.D+operation));}
        catch(Exception e){
            if(e.Message.StartsWith("Acesso negado") || e.Message.IndexOf("not authorized",StringComparison.OrdinalIgnoreCase)>=0 || e.Message.IndexOf("invalid username",StringComparison.OrdinalIgnoreCase)>=0)throw new Exception("Acesso negado. Confira a conta ONVIF, a permissão e o horário da câmera.");
            throw new Exception("Não foi possível consultar "+operation+". Confira conexão, permissão e suporte ONVIF do modelo.");
        }
    }
    internal static object Export(Request r,IPAddress local,Uri endpoint){
        return ExportTo(r,local,endpoint,Folder);
    }
    internal static object ExportTo(Request r,IPAddress local,Uri endpoint,string folder){
        bool web=r.mode=="web";
        if((!web && (r.mode!="onvif" || r.sdkBackup)) || r.previous!=endpoint.Host || String.IsNullOrEmpty(r.password) || String.IsNullOrWhiteSpace(r.user))
            throw new Exception("Confira o endereço selecionado e a conta da câmera.");
        if(endpoint.Scheme=="http"&&!r.allowHttp)throw new Exception("Confirme o uso de HTTP na rede confiável.");
        var device=web?WebCamera.BackupIdentity(local,endpoint,r):Query(r,local,endpoint,"GetDeviceInformation");
        string serial=Field(device,"SerialNumber"),model=Field(device,"Model"),hardware=Field(device,"HardwareId"),firmware=Field(device,"FirmwareVersion");
        if(model==""||serial==""||(!String.IsNullOrWhiteSpace(r.serial)&&!String.Equals(serial,r.serial.Trim(),StringComparison.OrdinalIgnoreCase)))
            throw new Exception("Modelo ou série ausente ou divergente. Repita a busca.");
        bool review=r.op=="backup_review";
        if(!review && (r.op!="camera_backup" || serial!=r.serial || model!=r.reviewedModel || hardware!=r.reviewedHardware || firmware!=r.reviewedFirmware))
            throw new Exception("A identificação mudou. Consulte novamente antes de criar a cópia.");
        var target=web?new Uri(endpoint,"/cgi-bin/Config.backup?action=All"):
            Target(endpoint,(string)Query(r,local,endpoint,"GetSystemUris").Element(Net.D+"SystemBackupUri"));
        if(review)return new {ip=endpoint.Host,model,serial,hardware,firmware,transport=target.Scheme};
        if(target.Scheme!=r.backupTransport)throw new Exception("Protocolo alterado. Revise novamente.");
        byte[] payload=r.sdkBackup?CameraInit.ExportSettings(r,serial):Download(r,local,target);
        try{return Save(folder,model,serial,hardware,firmware,payload,r.sdkBackup?"SDK":web?"CGI":"ONVIF");}
        catch(Exception){throw new Exception("Falha ao proteger ou verificar a cópia. Confira a conta do Windows, permissões e espaço em disco.");}
        finally{Array.Clear(payload,0,payload.Length);}
    }
    static byte[] Download(Request r,IPAddress local,Uri uri){
        var req=(HttpWebRequest)WebRequest.Create(uri);
        req.Method="GET";req.Proxy=null;req.AllowAutoRedirect=false;req.KeepAlive=false;
        req.Timeout=20000;req.ReadWriteTimeout=10000;req.CachePolicy=new System.Net.Cache.RequestCachePolicy(System.Net.Cache.RequestCacheLevel.NoCacheNoStore);
        req.ServicePoint.BindIPEndPointDelegate=delegate{return new IPEndPoint(local,0);};
        var creds=new CredentialCache();var account=new NetworkCredential(r.user,r.password);
        creds.Add(uri,"Digest",account);if(uri.Scheme=="https")creds.Add(uri,"Basic",account);req.Credentials=creds;
        try{
            using(var response=(HttpWebResponse)req.GetResponse()){
                if(response.StatusCode!=HttpStatusCode.OK)throw new Exception("Download incompleto ou redirecionado. Nenhuma cópia salva.");
                using(var s=response.GetResponseStream()){
                    var data=ReadBinary(s,response.ContentLength,response.ContentType,r.mode=="web");
                    if(r.mode=="web" && data.Length<32)throw new Exception("Resposta CGI curta demais para uma configuração. Tente o SDK.");
                    return data;
                }
            }
        }catch(WebException e){
            using(var response=e.Response as HttpWebResponse){
                if(r.mode=="web" && response!=null && (int)response.StatusCode!=401 && (int)response.StatusCode!=403)
                    throw new Exception("Exportação CGI indisponível (HTTP "+(int)response.StatusCode+"). Tente o SDK.");
                if(response!=null && ((int)response.StatusCode==401||(int)response.StatusCode==403))
                    throw new Exception("A conta não tem permissão para baixar a configuração.");
            }
            throw new Exception("Não foi possível baixar a configuração. Confira conexão, certificado e permissão.");
        }catch(IOException){throw new Exception("Download interrompido. Nenhuma cópia salva.");}
    }
    internal static byte[] ReadBinary(Stream stream,long length,string type,bool cgi=false){
        string mime=(type??"").Split(';')[0].Trim().ToLowerInvariant();
        if(!(cgi && mime=="application/binarytet-stream") && mime!="application/octet-stream" && mime!="application/zip" && mime!="application/x-gzip" && mime!="application/gzip" && mime!="application/x-binary")
            throw new Exception("O modelo não retornou um formato binário aceito pelo piloto.");
        if(length>Limit || length==0)throw new Exception("Arquivo vazio ou acima de 16 MiB.");
        var watch=System.Diagnostics.Stopwatch.StartNew();
        using(var buffer=new MemoryStream()){
            byte[] chunk=new byte[32768];int n;
            while((n=stream.Read(chunk,0,chunk.Length))>0){
                if(buffer.Length+n>Limit || watch.Elapsed.TotalSeconds>35)throw new Exception("O download excedeu 16 MiB ou o tempo permitido.");
                buffer.Write(chunk,0,n);
            }
            if(buffer.Length==0 || (length>=0&&length!=buffer.Length))throw new Exception("Cópia vazia ou incompleta.");
            var head=Encoding.UTF8.GetString(buffer.GetBuffer(),0,(int)Math.Min(buffer.Length,512)).TrimStart('\uFEFF',' ','\r','\n','\t');
            if(head.StartsWith("Error",StringComparison.OrdinalIgnoreCase)||head.StartsWith("<")||head.StartsWith("{")||head.StartsWith("[")){
                string kind=head.StartsWith("<")?"XML/HTML":head.StartsWith("Error",StringComparison.OrdinalIgnoreCase)?"erro":"JSON";
                if(cgi && kind=="JSON" && buffer.Length>=1024){
                    string text=Encoding.UTF8.GetString(buffer.GetBuffer(),0,(int)buffer.Length).TrimStart('\uFEFF').TrimEnd('\0',' ','\n','\r','\t');
                    int sections=0;
                    foreach(string name in new[]{"General","Network","Encode","VideoInOptions","Locales","NTP","VideoWidget","MotionDetect","VideoColor","Record","Alarm","Storage","Account"})
                        if(text.Contains("\""+name+"\""))sections++;
                    string shape=text.StartsWith("[")?"lista":"objeto";
                    try{
                        var parser=new System.Web.Script.Serialization.JavaScriptSerializer{MaxJsonLength=Limit,RecursionLimit=64};
                        var decoded=parser.DeserializeObject(text);
                        var map=decoded as System.Collections.IDictionary;
                        var list=decoded as object[];
                        if(map!=null)shape+=" com "+map.Count+" campos";
                        if(list!=null)shape+=" com "+list.Length+" itens";
                        if((map!=null && !map.Contains("error") && !map.Contains("Error")) || list!=null){
                            var found=new System.Collections.Generic.HashSet<string>();
                            FindSections(decoded,found,0);
                            if(found.Count>=3)return buffer.ToArray();
                        }
                    }catch(ArgumentException){shape+=" fora do padrão";}catch(InvalidOperationException){shape+=" fora do padrão";}
                    kind+=" ("+shape+", "+sections+" marcadores)";
                }
                throw new Exception("Resposta "+kind+" sem configuração reconhecida ("+buffer.Length+" bytes). Nenhum arquivo salvo."+(cgi?" Tente o SDK.":""));
            }
            return buffer.ToArray();
        }
    }
    static void FindSections(object node,System.Collections.Generic.HashSet<string> found,int depth){
        if(depth>8 || found.Count>=3)return;
        var fields=node as System.Collections.IDictionary;
        if(fields!=null){
            foreach(System.Collections.DictionaryEntry field in fields){
                var key=field.Key as string;
                if(key=="name" || key=="Name")key=field.Value as string;
                else if(!(field.Value is System.Collections.IDictionary || field.Value is object[]))continue;
                switch(key){
                    case "General":case "Network":case "Encode":case "VideoInOptions":case "Locales":case "NTP":case "VideoWidget":case "MotionDetect":case "VideoColor":case "Record":case "Alarm":case "Storage":case "Account":
                        found.Add(key);break;
                }
                FindSections(field.Value,found,depth+1);
            }
        }else if(node is object[])foreach(var item in (object[])node)FindSections(item,found,depth+1);
    }
    static string Hash(byte[] data){using(var h=SHA256.Create())return BitConverter.ToString(h.ComputeHash(data)).Replace("-","");}
    internal static object Save(string folder,string model,string serial,string hardware,string firmware,byte[] payload,string method="ONVIF"){
        if(payload.Length==0||payload.Length>Limit)throw new InvalidDataException();
        Directory.CreateDirectory(folder);
        string dest=Path.Combine(folder,"Camera-"+method+"-"+DateTime.Now.ToString("yyyyMMdd-HHmmss")+"-"+Guid.NewGuid().ToString("N")+".debackup");
        string tmp=dest+".part";
        try{
            using(var mem=new MemoryStream()){
                var w=new BinaryWriter(mem,Encoding.UTF8);
                foreach(string v in new[]{model,serial,hardware,firmware,DateTime.UtcNow.ToString("o"),Hash(payload)})w.Write(v);
                w.Write(payload.Length);w.Write(payload);w.Write(method);w.Flush();
                var raw=mem.ToArray();
                try{
                    var sealedBytes=ProtectedData.Protect(raw,Magic,DataProtectionScope.CurrentUser);
                    using(var file=new FileStream(tmp,FileMode.CreateNew,FileAccess.Write,FileShare.None)){
                        file.Write(Magic,0,Magic.Length);file.Write(sealedBytes,0,sealedBytes.Length);file.Flush(true);
                    }
                }finally{Array.Clear(raw,0,raw.Length);}
            }
            var receipt=Verify(tmp,dest,Hash(payload));
            File.Move(tmp,dest);return receipt;
        }finally{if(File.Exists(tmp))File.Delete(tmp);}
    }
    internal static object Verify(string path,string display,string expected){
        byte[] blob;
        using(var f=new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.Read)){
            if(f.Length>Limit+65536||!IsProtected(f))throw new InvalidDataException();
            f.Position=Magic.Length;blob=new BinaryReader(f).ReadBytes((int)f.Length-Magic.Length);
        }
        byte[] raw=ProtectedData.Unprotect(blob,Magic,DataProtectionScope.CurrentUser);
        try{
            using(var reader=new BinaryReader(new MemoryStream(raw))){
                string model=reader.ReadString(),serial=reader.ReadString(),hardware=reader.ReadString(),firmware=reader.ReadString(),created=reader.ReadString(),sha256=reader.ReadString();
                int size=reader.ReadInt32();
                if(size<1||size>Limit||reader.BaseStream.Length-reader.BaseStream.Position<size||
                    (expected!=null&&expected!=sha256)||Hash(reader.ReadBytes(size))!=sha256)throw new InvalidDataException();
                var method=reader.BaseStream.Position==reader.BaseStream.Length?"ONVIF":reader.ReadString();
                if(reader.BaseStream.Position!=reader.BaseStream.Length || (method!="ONVIF" && method!="CGI" && method!="SDK"))throw new InvalidDataException();
                DateTime instant;
                long? createdUnix=null;
                if(DateTime.TryParseExact(created,"o",System.Globalization.CultureInfo.InvariantCulture,System.Globalization.DateTimeStyles.RoundtripKind,out instant) && instant.Kind==DateTimeKind.Utc){
                    var epoch=new DateTime(1970,1,1,0,0,0,DateTimeKind.Utc);
                    if(instant>=epoch)createdUnix=(instant.Ticks-epoch.Ticks)/TimeSpan.TicksPerSecond;
                }
                return new {file=display,model,serial,hardware,firmware,created,createdUnix,sha256,size,method};
            }
        }finally{Array.Clear(raw,0,raw.Length);}
    }

    internal static object Library(string cursor){
        try{return ListCopies(Folder,cursor);}
        catch(Exception){throw new Exception("Não foi possível consultar a pasta local. Atualize a biblioteca e confira as permissões de leitura.");}
    }
    // The cursor is a file name for pagination only. Never accept a path from the UI.
    internal static object ListCopies(string folder,string cursor){
        var rows=new System.Collections.Generic.List<object>();
        string next="";
        int total=0;
        // Directory.Exists hides access errors. Only an absent folder on the first page is empty.
        FileAttributes attributes;
        try {attributes=File.GetAttributes(folder);}
        catch(FileNotFoundException){if(!String.IsNullOrEmpty(cursor))throw;return new {rows,next,folder,total};}
        catch(DirectoryNotFoundException){if(!String.IsNullOrEmpty(cursor))throw;return new {rows,next,folder,total};}
        if((attributes&FileAttributes.Directory)==0||(attributes&FileAttributes.ReparsePoint)!=0)throw new IOException();
        {
            var dir=new DirectoryInfo(folder);
            var files=dir.EnumerateFiles("*.debackup",SearchOption.TopDirectoryOnly)
                .Where(f=>String.Equals(f.Extension,".debackup",StringComparison.OrdinalIgnoreCase))
                .OrderByDescending(f=>f.LastWriteTimeUtc).ThenBy(f=>f.Name,StringComparer.Ordinal).ToList();
            total=files.Count;
            int start=0;
            if(!String.IsNullOrEmpty(cursor)){
                start=files.FindIndex(f=>f.Name==cursor)+1;
                if(start==0)throw new IOException();
            }
            long budget=64L*1024*1024;
            for(int i=start;i<files.Count;i++){
                var f=files[i];
                if(rows.Count>=24 || budget<=0){next=files[i-1].Name;break;}
                object receipt=null;
                try{
                    if((f.Attributes&FileAttributes.ReparsePoint)==0){
                        budget-=Math.Min(f.Length,Limit+65536);
                        receipt=Verify(f.FullName,f.FullName,null);
                    }
                }catch(IOException){}catch(InvalidDataException){}catch(CryptographicException){}
                catch(UnauthorizedAccessException){}catch(ArgumentException){}catch(FormatException){}
                rows.Add(new {name=f.Name,receipt});
            }
        }
        return new {rows,next,folder,total};
    }
    internal static object Inspect(){
        string path=null;bool failed=false;
        var t=new Thread(delegate(){
            try{using(var dialog=new OpenFileDialog{Title="Verificar cópia protegida",Filter="Backup da câmera (*.debackup)|*.debackup",InitialDirectory=Folder,RestoreDirectory=true}){
                if(dialog.ShowDialog()==DialogResult.OK)path=dialog.FileName;
            }}catch{failed=true;}
        });
        t.SetApartmentState(ApartmentState.STA);t.Start();t.Join();
        if(failed)throw new Exception("Não foi possível abrir o seletor de arquivos.");
        if(path==null)return new {cancelled=true};
        try{return Verify(path,path,null);}catch{throw new Exception("Cópia inválida, alterada ou inacessível com a conta atual do Windows.");}
    }
}

