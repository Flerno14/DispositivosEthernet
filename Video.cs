using System;
using System.IO;
using System.Net;
using System.Threading;

internal static partial class WebCamera {
    // Dedicated worker. Binary chunks use '@' + little-endian length.
    // Engine.Run sends its regular JSON error line if the stream fails.
    internal static void Video(IPAddress local, Uri device, NetworkCredential account, int channel, int stream) {
        if(channel<1 || channel>256 || stream<0 || stream>2 || String.IsNullOrEmpty(account.Password))
            throw new Exception("Confira o canal e as credenciais do painel.");
        bool snapshots=stream==2;
        var endpoint=new Uri(device, snapshots ? "/cgi-bin/snapshot.cgi?channel="+channel
            : "/cgi-bin/mjpg/video.cgi?channel="+channel+"&subtype="+stream);
        var output=Console.OpenStandardOutput();
        var buffer=new byte[32768];
        do {
            var start=System.Diagnostics.Stopwatch.StartNew();
            var request=(HttpWebRequest)WebRequest.Create(endpoint);
            request.Proxy=null;
            request.KeepAlive=false;
            request.AllowAutoRedirect=false;
            request.Timeout=request.ReadWriteTimeout=8000;
            request.CachePolicy=new System.Net.Cache.RequestCachePolicy(System.Net.Cache.RequestCacheLevel.NoCacheNoStore);
            request.ServicePoint.BindIPEndPointDelegate=delegate{return new IPEndPoint(local,0);};
            var credentials=new ChallengeCredentials();
            credentials.Cache.Add(endpoint,"Digest",account);
            if(endpoint.Scheme=="https")credentials.Cache.Add(endpoint,"Basic",account);
            request.Credentials=credentials;
            try {
                using(var response=(HttpWebResponse)request.GetResponse()){
                    if(response.StatusCode!=HttpStatusCode.OK)
                        throw new Exception("O painel não disponibilizou o vídeo nesta porta.");
                    if(!credentials.Used)
                        throw new Exception("O painel não confirmou a autenticação para o vídeo.");
                    string type=(response.ContentType??"").Split(';')[0].Trim().ToLowerInvariant();
                    if(snapshots ? type!="image/jpeg" && type!="image/jpg" : type!="multipart/x-mixed-replace" && type!="multipart/mixed" && type!="video/x-motion-jpeg")
                        throw new Exception(snapshots?"A câmera não forneceu uma foto JPEG.":"Fluxo MJPEG indisponível. Experimente outro perfil ou Fotos.");
                    using(var input=response.GetResponseStream()){
                        int count;
                        while((count=input.Read(buffer,0,buffer.Length))>0){
                            output.WriteByte(64);
                            output.Write(BitConverter.GetBytes(count),0,4);
                            output.Write(buffer,0,count);
                        }
                    }
                }
            } catch(WebException ex) {
                using(var response=ex.Response as HttpWebResponse){
                    if(response==null)throw new Exception("Sem resposta do painel. Confira a conexão, a porta e o protocolo.");
                    if(response.StatusCode==HttpStatusCode.Unauthorized || response.StatusCode==HttpStatusCode.Forbidden)
                        throw new Exception("Acesso recusado. Confira o usuário, a senha e a permissão de vídeo.");
                    throw new Exception("Vídeo indisponível (HTTP "+(int)response.StatusCode+"). Confira o canal e o perfil.");
                }
            }
            if(!snapshots)throw new Exception("O dispositivo encerrou o fluxo MJPEG.");
            int wait=1000-(int)start.ElapsedMilliseconds;
            if(wait>0)Thread.Sleep(wait);
        }while(true);
    }
}
