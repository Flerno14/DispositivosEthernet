using System;
using System.Linq;
using System.IO;

// Offline tests. Build alongside the engine sources with /main:Regression.
internal static class Regression {
    static void Check(bool ok,string name){
        if(!ok)throw new Exception(name);
        Console.WriteLine("OK "+name);
    }
    static Device Sample(string mac,string source){
        return new Device{IP="10.0.0.10",MAC=mac,Source=source};
    }
    static Device ParseReply(string name,string mac) {
        var info=new System.Collections.Generic.Dictionary<string,object>{{"DeviceType","SS 5532 MF W"},{name,mac}};
        var json=new System.Web.Script.Serialization.JavaScriptSerializer().Serialize(new{ @params=new{deviceInfo=info}});
        var header=new byte[32];header[0]=32;
        System.Text.Encoding.ASCII.GetBytes("DHIP").CopyTo(header,4);
        return VendorDiscovery.Parse(header.Concat(System.Text.Encoding.UTF8.GetBytes(json)).ToArray(),System.Net.IPAddress.Parse("10.0.0.10"));
    }
    static void LocalDiscovery(){
        const string mac="02-00-00-00-00-01", sdkName="SDK Intelbras/Dahua";
        foreach(var key in new[]{"mac","Mac","MAC","MacAddress","MACAddress"})
            foreach(var text in new[]{mac,"02:00:00:00:00:01","020000000001","0200.0000.0001"})
                Check(ParseReply(key,text).MAC==mac,"MAC "+key+" "+text);
        foreach(var text in new[]{"","000000000000","010000000001","FFFFFFFFFFFF","not-a-mac"})
            Check(ParseReply("MAC",text).MAC=="","invalid identity "+text);
        var link=new Cable{IP=System.Net.IPAddress.Parse("10.0.0.1"),Mask=System.Net.IPAddress.Parse("255.255.255.0")};
        var vendor=ParseReply("MAC","");
        var cache=Sample(mac,"Cache ARP");cache.IP="10.0.0.11";
        var stale=Sample(mac,"Cache ARP");stale.IP="192.168.243.108";
        var factory=Sample(mac,"Cache ARP");factory.IP="192.168.1.108";
        int attempts=0;
        var ambiguous=Net.FinishDiscovery(new DiscoveryResult(),new Device[0],new DiscoveryResult(),()=>new[]{stale,factory},()=>{attempts++;return new DiscoveryResult();});
        Check(attempts==1 && ambiguous.Devices.Count==2 && ambiguous.Devices.All(d=>d.Info["arp_candidates"]=="192.168.1.108, 192.168.243.108"),"group ARP without assigning IP");
        var direct=Sample(mac,sdkName);direct.IP=factory.IP;direct.Info["serial"]="S1";direct.Info["initialization"]="new";
        var answer=new DiscoveryResult();answer.Devices.Add(direct);
        var recovered=Net.FinishDiscovery(new DiscoveryResult(),new Device[0],new DiscoveryResult(),()=>new[]{stale,factory},()=>answer);
        Check(recovered.Devices.Single().IP==factory.IP && recovered.Devices.Single().Info["initialization"]=="new","confirmed factory IP");
        Check(!Net.CacheAliases(new[]{direct,stale}).Any(),"never group live identities");
        var peers=new[]{vendor,Sample("","ONVIF"),cache,new Device{IP="10.0.0.1",Source="DHDiscover"},new Device{IP="10.0.1.9",Source="ONVIF"},new Device{IP="10.0.0.255",Source="ONVIF"}};
        Check(Net.LocalResponders(link,peers).SequenceEqual(new[]{"10.0.0.10"}),"only unique local responders");
        var sdk=new DiscoveryResult();sdk.Devices.Add(Sample(mac,sdkName));
        var found=Net.FinishDiscovery(new DiscoveryResult(),new[]{vendor,Sample("","ONVIF")},sdk,()=>new[]{Sample(mac,"Cache ARP")}).Devices.Single();
        Check(found.MAC==mac && found.Model==vendor.Model,"SDK supplies missing MAC");
        Check(found.Info["origins"]==sdkName+" + DHDiscover + ONVIF + Cache ARP" && found.Info["mac_origins"]==sdkName+" + Cache ARP","source attribution");
        var partial=new DiscoveryResult();partial.Warnings.Add("sdk unavailable");
        var late=Net.FinishDiscovery(new DiscoveryResult(),new[]{ParseReply("MAC","")},partial,()=>new[]{Sample(mac,"Cache ARP")});
        Check(late.Devices.Single().MAC==mac && late.Warnings.Count==1,"late ARP without SDK");
        var offline=Net.FinishDiscovery(new DiscoveryResult(),new[]{ParseReply("MAC",mac)},partial,()=>{throw new IOException();});
        Check(offline.Devices.Single().MAC==mac && offline.Warnings.Count==2,"ARP failure preserves other replies");
        var conflict=new DiscoveryResult();conflict.Devices.Add(Sample(mac,sdkName));
        var split=Net.FinishDiscovery(new DiscoveryResult(),new[]{ParseReply("MAC","020000000002")},conflict,()=>new Device[0]);
        Check(split.Devices.Count==2 && split.Devices.All(d=>d.Info.ContainsKey("conflict"))&&split.Devices.All(d=>!d.Info["origins"].Contains("+")),"no identity merge on conflict");
    }
    static void RestartSafety(){
        const string mac="02-00-00-00-00-01";
        var d=Sample(mac,"SDK"); d.Info["serial"]="MOCK";
        var r=new Request{op="reboot",previous=d.IP,mac=mac,serial="MOCK"};
        Check(CameraInit.SameCamera(d,r),"confirmed MAC and serial");
        d.MAC="02-00-00-00-00-02";
        Check(!CameraInit.SameCamera(d,r),"wrong MAC");
        d.MAC=mac;d.Info["serial"]="OTHER";
        Check(!CameraInit.SameCamera(d,r),"wrong serial");
        int calls=0;
        Func<bool> ok=()=>{calls++;return true;};
        bool rejected=false;
        try{CameraInit.SendRestart(r,"OTHER",ok,()=>0);}catch(Exception){rejected=true;}
        Check(rejected && calls==0 && r.phase=="before_send","mismatch prevents reboot");
        CameraInit.SendRestart(r,"MOCK",ok,()=>0);
        Check(calls==1 && r.phase=="readback","single SDK request");
        try{CameraInit.SendRestart(r,"MOCK",ok,()=>0);}catch(Exception){}
        Check(calls==1,"no replay");
        r=new Request{op="reboot",serial="MOCK"};
        try{CameraInit.SendRestart(r,"MOCK",()=>{calls++;return false;},()=>1);}catch(Exception){}
        Check(calls==2 && r.phase=="sending","uncertain SDK result");
        try{CameraInit.SendRestart(r,"MOCK",ok,()=>0);}catch(Exception){}
        Check(calls==2,"no retry after error");
    }
    public static void Main(){
        RestartSafety();
        LocalDiscovery();
        string temporary=Path.GetTempFileName();
        try{
            File.WriteAllText(temporary,"abc");
            string digest;
            using(var stream=File.OpenRead(temporary)){
                digest=Maintenance.Digest(stream);
                Check(digest=="BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD","known SHA-256");
                Maintenance.Verify(stream,digest);
                Check(stream.Position==0,"rewound before transfer");
                bool locked=false;
                try{using(var writer=File.OpenWrite(temporary)){} }catch(IOException){locked=true;}
                Check(locked,"file locked against writers");
            }
            File.WriteAllText(temporary,"abd");
            bool changed=false;
            using(var stream=File.OpenRead(temporary)){
                try{Maintenance.Verify(stream,digest);}catch(Exception){changed=true;}
            }
            Check(changed,"replacement at same path rejected");
            File.WriteAllText(temporary,"");
            bool empty=false;
            try{Maintenance.Review(temporary);}catch(Exception){empty=true;}
            Check(empty,"empty artifact rejected");
        }finally{File.Delete(temporary);}
        const string a="02-00-00-00-00-01",b="02-00-00-00-00-02";
        var sdk=Sample(a,"SDK");sdk.Info["serial"]="A";
        var vendor=Sample(b,"DHDiscover");vendor.Info["serial"]="B";
        var result=new DiscoveryResult();
        result.Consolidate(new[]{sdk,vendor,Sample(a.Replace('-',':'),"DHDiscover"),Sample("","ONVIF"),Sample(b,"Cache ARP")});
        Check(result.Devices.Count==2 && result.Devices.All(d=>d.Info.ContainsKey("conflict")),"distinct MACs");
        Check(result.Devices.Single(d=>d.MAC==a).Info["serial"]=="A" && result.Devices.Single(d=>d.MAC==b).Info["serial"]=="B","separate identities");
        Check(MacVerification.Match(result.Devices,a,sdk.IP)==null,"ambiguous confirmation rejected");
        var single=new DiscoveryResult();
        single.Consolidate(new[]{Sample("","Resposta ICMP"),Sample(a,"SDK"),Sample(a,"Cache ARP"),Sample("","ONVIF")});
        Check(single.Devices.Count==1 && single.Devices[0].MAC==a && single.Warnings.Count==0,"matching sources merged");
        var request=new Request{conflicts=new[]{sdk.IP}};
        bool blocked=false;
        try{request.CheckTarget(sdk.IP);}catch(Exception){blocked=true;}
        Check(blocked,"ambiguous target blocked");
        request.CheckTarget("10.0.0.11");
        var change=new Request{address="10.0.0.12",previous="10.0.0.11",occupied=new[]{"10.0.0.12"}};
        blocked=false;
        try{change.CheckDestination();}catch(Exception){blocked=true;}
        Check(blocked,"single known occupant blocked");
        change.dhcp=true;
        change.CheckDestination();
        change.dhcp=false;
        change.previous=change.address;
        change.CheckDestination();
        Check(true,"DHCP and unchanged address allowed");
        var ntp=NtpSettings.Parse("table.NTP.Enable=true\r\ntable.NTP.Address=time.example.org\r\ntable.NTP.Port=123\r\ntable.NTP.UpdatePeriod=60");
        Check(ntp.enabled && ntp.port==123 && ntp.minutes==60 && ntp.Query().Contains("NTP.Address=time.example.org"),"CGI NTP roundtrip");
        Check(!ntp.Same(new NtpSettings{enabled=false,port=123,minutes=60,server=ntp.server}),"NTP changed after review");
        bool incomplete=false;
        try{NtpSettings.Parse("table.NTP.Enable=false");}catch(Exception){incomplete=true;}
        Check(incomplete,"partial NTP rejected");
        Check(WebCamera.LocalClock("result = 2026-1-3 21:02:32")==new DateTime(2026,1,3,21,2,32),"local CGI clock");
        var plan=new Request{token="eth0",address="10.0.0.33",prefix=24,gateway="10.0.0.1",mac=a};
        var port=new Port{Token="eth0",Mac=a,CurrentIP=plan.address,Automatic=false,Prefix=24,Gateway=plan.gateway};
        Check(MacVerification.CompareNetwork(plan,port,plan.address).Contains(plan.gateway),"full network readback");
        foreach(string part in new[]{"mask","gateway","dhcp","mac","token","ip"}){
            var actual=new Port{Token=part=="token"?"eth1":"eth0",Mac=part=="mac"?b:a,CurrentIP=part=="ip"?"10.0.0.21":plan.address,Automatic=part=="dhcp",Prefix=part=="mask"?23:24,Gateway=part=="gateway"?null:plan.gateway};
            bool mismatch=false;
            try{MacVerification.CompareNetwork(plan,actual,plan.address);}catch(Exception){mismatch=true;}
            Check(mismatch,"pending "+part);
        }
        plan.dhcp=true;
        port.Automatic=true;
        port.Gateway="10.0.0.254";
        port.Prefix=23;
        Check(MacVerification.CompareNetwork(plan,port,port.CurrentIP).Contains("ativo"),"DHCP observed settings");
        var roots=CameraInit.Roots().ToArray();
        var installed=roots.Where(r=>File.Exists(Path.Combine(r,"dhnetsdk.dll"))).ToArray();
        foreach(var root in installed){
            CameraInit.WithVerifiedFile(new[]{root},"dhnetsdk.dll",file=>Check(Path.GetDirectoryName(file)==root,"SDK "+root),CameraInit.SdkHash);
        }
        if(installed.Length>0){
            CameraInit.WithVerifiedFile(roots,"dhnetsdk.dll",file=>Check(Path.GetDirectoryName(file)==installed[0],"installation priority"),CameraInit.SdkHash);
            CameraInit.WithVerifiedFile(new[]{Path.Combine(roots[0],"absent"),installed.Last()},"dhnetsdk.dll",file=>Check(Path.GetDirectoryName(file)==installed.Last(),"fallback"),CameraInit.SdkHash);
            bool refused=false;
            try{CameraInit.WithVerifiedFile(roots,"dhnetsdk.dll",file=>{},"invalid");}catch(Exception){refused=true;}
            Check(refused,"unrecognized digest rejected");
        }
    }
}
