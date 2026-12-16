using System;
using System.Linq;
using System.Net;
using System.Xml.Linq;

internal static class Gateway {
    internal static void Validate(string address,int prefix,string gateway) {
        if(gateway=="")return;
        var ip=Net.StaticAddress(address,prefix);
        var router=Net.StaticAddress(gateway,prefix);
        if(ip.Equals(router))throw new Exception("O gateway deve ser diferente do IP do equipamento.");
        var a=ip.GetAddressBytes();var b=router.GetAddressBytes();
        for(int bit=0;bit<prefix;bit++)
            if(((a[bit/8]^b[bit/8]) & (128>>(bit%8)))!=0)
                throw new Exception("O gateway deve pertencer à sub-rede do novo IP.");
    }
    internal static XElement Read(IPAddress local,Uri endpoint,Request r) {
        var reply=Net.Call(local,endpoint,r.user,r.password,new XElement(Net.D+"GetNetworkDefaultGateway"));
        var gateways=reply.Element(Net.D+"NetworkGateway");
        if(gateways==null)throw new Exception("Resposta ONVIF sem a lista de gateways.");
        return gateways;
    }
    internal static string Single(XElement gateways) {
        var v4=gateways.Elements(Net.T+"IPv4Address").Select(v=>v.Value).ToArray();
        return v4.Length>1?null:v4.Length==0||v4[0]=="0.0.0.0"?"":v4[0];
    }
    internal static void Finish(IPAddress local,Uri endpoint,Request r) {
        Validate(r.address,r.prefix,r.gateway);
        var current=Read(local,endpoint,r);
        string value=Single(current);
        if(value==r.gateway)return;
        if(value==null || value!=r.oldGateway)throw new Exception("A lista de gateways mudou. Leia as interfaces novamente.");
        var set=new XElement(Net.D+"SetNetworkDefaultGateway");
        if(r.gateway!="")set.Add(new XElement(Net.D+"IPv4Address",r.gateway));
        set.Add(current.Elements(Net.T+"IPv6Address").Select(v=>new XElement(Net.D+"IPv6Address",v.Value)));
        Net.Call(local,endpoint,r.user,r.password,set);
        if(Single(Read(local,endpoint,r))!=r.gateway)throw new Exception("O valor lido após a gravação difere do solicitado.");
    }
}
