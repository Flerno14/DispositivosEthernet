using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.RegularExpressions;
using System.Web.Script.Serialization;

internal static class VendorDiscovery
{
    private const int HeaderSize = 32;
    private static readonly IPEndPoint Group = new IPEndPoint(IPAddress.Parse("239.255.255.251"), 37810);

    internal static List<Device> Discover(IPAddress local)
    {
        var found = new Dictionary<string, Device>();
        using (var udp = new UdpClient(new IPEndPoint(local, 0)))
        {
            udp.Client.SetSocketOption(SocketOptionLevel.IP, SocketOptionName.MulticastInterface, local.GetAddressBytes());
            udp.Client.SetSocketOption(SocketOptionLevel.IP, SocketOptionName.MulticastTimeToLive, 1);
            udp.Client.ReceiveTimeout = 200;
            byte[] request = Probe();
            var elapsed = Stopwatch.StartNew();
            long nextSend = 0;
            while (elapsed.ElapsedMilliseconds < 2400)
            {
                if (elapsed.ElapsedMilliseconds >= nextSend)
                {
                    udp.Send(request, request.Length, Group);
                    nextSend += 1250;
                }
                IPEndPoint sender = new IPEndPoint(IPAddress.Any, 0);
                try
                {
                    byte[] data = udp.Receive(ref sender);
                    if (sender.Address.Equals(local)) continue;
                    var device = Parse(data, sender.Address);
                    if (device != null) found[device.Identity] = device;
                }
                catch (SocketException e)
                {
                    if (e.SocketErrorCode != SocketError.TimedOut && e.SocketErrorCode != SocketError.ConnectionReset) throw;
                }
            }
        }
        return new List<Device>(found.Values);
    }

    internal static byte[] Probe()
    {
        byte[] body = Encoding.ASCII.GetBytes("{\"method\":\"DHDiscover.search\",\"params\":{\"mac\":\"\",\"uni\":1}}");
        byte[] result = new byte[HeaderSize + body.Length];
        result[0] = HeaderSize;
        Encoding.ASCII.GetBytes("DHIP").CopyTo(result, 4);
        BitConverter.GetBytes(body.Length).CopyTo(result, 16);
        BitConverter.GetBytes(body.Length).CopyTo(result, 24);
        body.CopyTo(result, HeaderSize);
        return result;
    }

    internal static List<Device> DiscoverRange(IPAddress local, uint index, IEnumerable<IPAddress> targets)
    {
        var allowed = new HashSet<IPAddress>(targets);
        var found = new Dictionary<string,Device>();
        using (var udp = new UdpClient(new IPEndPoint(local,0))) {
            // Windows IP_UNICAST_IF expects the interface index in network byte order.
            udp.Client.SetSocketOption(SocketOptionLevel.IP,(SocketOptionName)31,IPAddress.HostToNetworkOrder((int)index));
            udp.Client.ReceiveBufferSize = 1024 * 1024;
            var request = Probe();
            using (IEnumerator<IPAddress> addresses = allowed.GetEnumerator()) {
                bool more = true;
                while (more) {
                    for (int i=0; i<32; i++) {
                        more=addresses.MoveNext();
                        if (!more) break;
                        udp.Send(request,request.Length,new IPEndPoint(addresses.Current,Group.Port));
                    }
                    var timer=Stopwatch.StartNew();
                    while(timer.ElapsedMilliseconds<(more?80:1000)) {
                        if(!udp.Client.Poll(20000,SelectMode.SelectRead)) continue;
                        IPEndPoint peer=new IPEndPoint(IPAddress.Any,0);
                        byte[] packet;
                        try {packet=udp.Receive(ref peer);}
                        catch(SocketException e){if(e.SocketErrorCode==SocketError.ConnectionReset)continue;throw;}
                        if(!allowed.Contains(peer.Address))continue;
                        var device=Parse(packet,peer.Address);
                        if(device!=null)found[device.Identity]=device;
                    }
                }
            }
        }
        return new List<Device>(found.Values);
    }

    private static string Field(Dictionary<string,object> obj, string name)
    {
        object value;
        return obj.TryGetValue(name, out value) ? Convert.ToString(value, CultureInfo.InvariantCulture) : "";
    }

    internal static string ReadMac(params Dictionary<string,object>[] sections)
    {
        foreach(var section in sections){
            if(section==null)continue;
            foreach(var field in section){
                if(!string.Equals(field.Key,"mac",StringComparison.OrdinalIgnoreCase) &&
                   !string.Equals(field.Key,"macAddress",StringComparison.OrdinalIgnoreCase))continue;
                var raw=(field.Value as string??"").Trim();
                if(!Regex.IsMatch(raw,@"\A(?:[0-9a-fA-F]{12}|[0-9a-fA-F]{2}(?:[:-][0-9a-fA-F]{2}){5}|[0-9a-fA-F]{4}(?:\.[0-9a-fA-F]{4}){2})\z"))continue;
                var mac=MacVerification.Normalize(raw);
                if(mac.Length!=0)return mac;
            }
        }
        return "";
    }

    internal static Device Parse(byte[] packet, IPAddress source)
    {
        if (source.AddressFamily != AddressFamily.InterNetwork || IPAddress.IsLoopback(source)) return null;
        var first = source.GetAddressBytes()[0];
        if (first == 0 || first >= 224 || packet.Length <= HeaderSize || packet.Length > 32768) return null;
        if (Encoding.ASCII.GetString(packet, 4, 4) != "DHIP") return null;
        int offset = BitConverter.ToInt32(packet, 0);
        if (offset < HeaderSize || offset > 128 || offset >= packet.Length) return null;
        string json = Encoding.UTF8.GetString(packet, offset, packet.Length - offset).TrimEnd('\0');
        var parser = new JavaScriptSerializer { MaxJsonLength = 32768, RecursionLimit = 24 };
        Dictionary<string, object> obj;
        try { obj = parser.DeserializeObject(json) as Dictionary<string, object>; }
        catch (ArgumentException) { return null; }
        catch (InvalidOperationException) { return null; }
        object value;
        if (obj == null || !obj.TryGetValue("params", out value)) return null;
        var parameters = value as Dictionary<string,object>;
        if (parameters == null || !parameters.TryGetValue("deviceInfo", out value)) return null;
        var info = value as Dictionary<string,object>;
        if (info == null) return null;
        Dictionary<string,object> ipv4=null;
        if (info.TryGetValue("IPv4Address", out value))
        {
            ipv4 = value as Dictionary<string,object>;
            string reported = ipv4 == null ? "" : Field(ipv4, "IPAddress");
            IPAddress reportedIP;
            if (reported.Length != 0 && (!IPAddress.TryParse(reported, out reportedIP) || !source.Equals(reportedIP))) return null;
        }
        string model = Field(info, "DeviceType");
        if (model.Length == 0 && Field(info, "SerialNo").Length == 0 && Field(info, "DeviceClass").Length == 0) return null;
        string mac = ReadMac(info,ipv4,parameters);
        int port;
        bool knownPort = int.TryParse(Field(info, "HttpPort"), out port) && port >= 1 && port <= 65535;
        if (!knownPort) port = 80;
        model = Regex.Replace(model, @"[^\p{L}\p{N} ._/-]", "").Trim();
        if (model.Length > 60) model = model.Substring(0, 60);
        var result = new Device {
            IP = source.ToString(),
            MAC = mac,
            Source = "DHDiscover",
            Model = model,
            WebURL = knownPort ? new UriBuilder("http", source.ToString(), port).Uri.AbsoluteUri : null,
            URL = new UriBuilder("http", source.ToString(), port, "/onvif/device_service").Uri.AbsoluteUri
        };
        result.Info["kind"]=Field(info,"DeviceClass");
        int channels;
        if(int.TryParse(Field(info,"VideoInputChannels"),out channels)&&channels>=0&&channels<=4096)
            result.Info["videoInputs"]=channels.ToString();
        if(int.TryParse(Field(info,"RemoteVideoInputChannels"),out channels)&&channels>=0&&channels<=4096)
            result.Info["remoteVideoInputs"]=channels.ToString();
        // Only accept an explicit boolean, never infer readiness from connectivity.
        object initialized;
        if(info.TryGetValue("Initialized",out initialized) && initialized is bool)
            result.Info["initialization"]=(bool)initialized?"ready":"new";
        result.Info["serial"]=Field(info,"SerialNo");
        result.Info["firmware"]=Field(info,"SoftwareVersion");
        result.Info["date"]=Field(info,"BuildDate");
        if(result.Info["date"]=="")result.Info["date"]=Field(info,"BuildTime");
        int servicePort;
        if(int.TryParse(Field(info,"Port"),out servicePort) && servicePort>0 && servicePort<=65535)result.Info["port"]=servicePort.ToString();
        if(ipv4!=null){
            result.Info["mask"]=Field(ipv4,"SubnetMask");
            result.Info["gateway"]=Field(ipv4,"DefaultGateway");
        }
        return result;
    }
}


