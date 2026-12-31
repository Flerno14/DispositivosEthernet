# Testes locais do componente de produção, sem acessar a rede externa.
$ErrorActionPreference='Stop'
$asm=[Reflection.Assembly]::LoadFrom((Resolve-Path "$PSScriptRoot/../Rede.dll").Path)
Add-Type -TypeDefinition @'
using System;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading.Tasks;
public sealed class LocalService : IDisposable {
    readonly TcpListener server = new TcpListener(IPAddress.Loopback,0);
    public int Port { get {return ((IPEndPoint)server.LocalEndpoint).Port;} }
    readonly Task<string> firstLine;
    public LocalService(string response){
        server.Start();
        firstLine=Task.Run<string>(()=> {
            using(var client=server.AcceptTcpClient()){
                if(response==null)return "";
                using(var stream=client.GetStream()){
                    stream.ReadTimeout=3000;
                    var reader=new System.IO.StreamReader(stream);
                    var line=reader.ReadLine();
                    string h;
                    while(!String.IsNullOrEmpty(h=reader.ReadLine())){
                        if(h.StartsWith("Authorization:",StringComparison.OrdinalIgnoreCase))throw new Exception("Credentials sent");
                    }
                    var bytes=Encoding.ASCII.GetBytes(response+"\r\nContent-Length: 0\r\n\r\n");
                    stream.Write(bytes,0,bytes.Length);
                    return line;
                }
            }
        });
    }
    public string First(){if(!firstLine.Wait(3000))throw new Exception("Timeout");return firstLine.Result;}
    public void Dispose(){ server.Stop(); }
}
'@
$web=[LocalService]::new("HTTP/1.1 401 Unauthorized")
$video=[LocalService]::new("RTSP/1.0 200 OK")
$tcp=[LocalService]::new($null)
try{
    $link=[Cable]::new()
    $link.IP=[Net.IPAddress]::Loopback
    $r=[Activator]::CreateInstance($asm.GetType('Request'),$true)
    $r.previous='127.0.0.1'
    $r.local='127.0.0.1'
    $r.restartPort=$tcp.Port
    $r.rtspPort=$video.Port
    $method=$asm.GetType('CameraInit').GetMethod('Connectivity',[Reflection.BindingFlags]'Static,NonPublic')
    $url=[Uri]("http://127.0.0.1:"+$web.Port+"/private")
    $v=$method.Invoke($null,@($r.PSObject.BaseObject,$link.PSObject.BaseObject,$url.PSObject.BaseObject))
    if(!$v.web -or !$v.rtsp -or !$v.service){throw 'Service response missing'}
    if(!$web.First().StartsWith("HEAD / HTTP/") -or !$video.First().StartsWith("OPTIONS rtsp://")){throw 'Unexpected request'}
    $null=$tcp.First()
    "OK $([IntPtr]::Size*8) bits - HTTP 401, RTSP OPTIONS, TCP, no credentials"
}finally{
    $tcp.Dispose()
    $video.Dispose()
    $web.Dispose()
}
