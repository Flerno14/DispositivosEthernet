using System;
using System.IO;
using System.Net;
using System.Threading;
using System.Xml;
using System.Xml.Linq;

internal static class Maintenance {
    public static string PickFile(bool inventory=false,bool report=false) {
        string path=null; Exception error=null;
        var thread=new Thread(delegate() {
            try { using(System.Windows.Forms.FileDialog dialog=inventory
                ? (System.Windows.Forms.FileDialog)new System.Windows.Forms.SaveFileDialog{Filter="CSV (*.csv)|*.csv",DefaultExt="csv",AddExtension=true,OverwritePrompt=true,FileName=(report?"Relatorio-lote-":"Inventario-")+DateTime.Now.ToString("yyyyMMdd-HHmmss")+".csv"}
                : new System.Windows.Forms.OpenFileDialog()){
                dialog.RestoreDirectory=true;
                dialog.Title=report?"Exportar relatório do lote":inventory?"Exportar inventário":"Selecionar arquivo de manutenção";
                if(dialog.ShowDialog()==System.Windows.Forms.DialogResult.OK)path=dialog.FileName;
            }} catch(Exception e){error=e;}
        });
        thread.SetApartmentState(ApartmentState.STA);thread.Start();thread.Join();
        if(error!=null)throw error;
        return path;
    }
    public static void Initialize(Request r, Uri endpoint, Cable link) {
        if (!System.Text.RegularExpressions.Regex.IsMatch(r.mac??"", @"\A[0-9A-Fa-f]{2}(?:[:-][0-9A-Fa-f]{2}){5}\z") || String.IsNullOrEmpty(r.password))
            throw new Exception("Informe o MAC da câmera e a nova senha.");
        CameraInit.Activate(new CameraInit.Input {local=r.local,ip=endpoint.Host,mac=r.mac,password=r.password,email=r.email,serial=r.serial,outside=link.OutsideSubnet(endpoint.Host),sending=()=>r.phase="sending"});
    }
    internal static string Digest(FileStream file){
        if(CameraBackup.IsProtected(file))throw new Exception("Cópia protegida do piloto. Não envie este arquivo como backup nativo ou firmware.");
        if(file.Length==0)throw new Exception("O arquivo está vazio.");
        file.Position=0;
        using(var hash=System.Security.Cryptography.SHA256.Create()){
            string value=BitConverter.ToString(hash.ComputeHash(file)).Replace("-","");
            file.Position=0;
            return value;
        }
    }
    internal static object Review(string path){
        using(var file=new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.Read))
            return new {sha256=Digest(file),size=file.Length};
    }
    internal static void Verify(FileStream file,string expected){
        if(String.IsNullOrEmpty(expected)||!String.Equals(Digest(file),expected,StringComparison.OrdinalIgnoreCase))
            throw new Exception("O arquivo mudou ou não foi revisado. Revise o arquivo antes do envio.");
    }
    public static void Upload(Request r, IPAddress local, Uri endpoint) {
        bool firmware=r.op=="firmware";
        if(string.IsNullOrEmpty(r.password))throw new Exception("Informe a senha ONVIF.");
        using(var file=new FileStream(r.file,FileMode.Open,FileAccess.Read,FileShare.Read)){
            Verify(file,r.fileHash);
            var identity=Net.Call(local,endpoint,r.user,r.password,new XElement(Net.D+"GetDeviceInformation"));
            string serial=(string)identity.Element(Net.D+"SerialNumber");
            if(String.IsNullOrWhiteSpace(r.serial) || !String.Equals(r.serial.Trim(),(serial??"").Trim(),StringComparison.OrdinalIgnoreCase))
                throw new Exception("O número de série ONVIF difere do dispositivo selecionado. Refaça a busca.");
            if((r.reviewedModel??"")!=((string)identity.Element(Net.D+"Model")??"") ||
               (r.reviewedHardware??"")!=((string)identity.Element(Net.D+"HardwareId")??"") ||
               (r.reviewedFirmware??"")!=((string)identity.Element(Net.D+"FirmwareVersion")??""))
                throw new Exception("A identificação da câmera mudou. Revise novamente antes de enviar.");
            r.phase="sending";
            var start=Net.Call(local,endpoint,r.user,r.password,new XElement(Net.D+(firmware?"StartFirmwareUpgrade":"StartSystemRestore")));
            Uri upload;
            if(!Uri.TryCreate((string)start.Element(Net.D+"UploadUri"),UriKind.Absolute,out upload) || upload.Host!=endpoint.Host ||
                (upload.Scheme!="https" && (upload.Scheme!="http" || endpoint.Scheme=="https")) || upload.UserInfo!="" || upload.Fragment!="")
                throw new Exception("Endereço de envio inválido para esta câmera.");
            var delay=(string)start.Element(Net.D+"UploadDelay");
            if(delay!=null){
                var wait=XmlConvert.ToTimeSpan(delay);
                if(wait<TimeSpan.Zero || wait>TimeSpan.FromMinutes(10))throw new Exception("Prazo de envio fora do intervalo suportado.");
                Thread.Sleep(wait);
            }
            var req=(HttpWebRequest)WebRequest.Create(upload);
            req.Method="POST"; req.ContentType="application/octet-stream"; req.ContentLength=file.Length;
            req.AllowAutoRedirect=false; req.Proxy=null; req.Timeout=600000; req.ReadWriteTimeout=120000;
            req.ServicePoint.BindIPEndPointDelegate=delegate{return new IPEndPoint(local,0);};
            var credentials=new CredentialCache(); var account=new NetworkCredential(r.user,r.password);
            credentials.Add(upload,"Digest",account);
            if(upload.Scheme=="https") credentials.Add(upload,"Basic",account);
            req.Credentials=credentials;
            try {
                using(var stream=req.GetRequestStream())file.CopyTo(stream);
                using(var response=(HttpWebResponse)req.GetResponse()){
                    if((int)response.StatusCode<200 || (int)response.StatusCode>=300)throw new Exception("O equipamento não confirmou o envio.");
                }
            } catch(WebException e){
                using(var response=e.Response as HttpWebResponse){
                    if(response!=null && (int)response.StatusCode==415)throw new Exception("O equipamento recusou o formato deste arquivo.");
                    throw new Exception("Envio sem confirmação. Verifique a câmera antes de repetir. "+e.Message);
                }
            }
        }
    }
}





