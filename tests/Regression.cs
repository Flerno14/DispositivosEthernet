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
    public static void Main(){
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
