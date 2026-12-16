using System;
using System.Linq;
using System.Net;
using System.Net.Sockets;
using System.Xml.Linq;

class Port {
    public string Token, Mac, Addresses, CurrentIP, Gateway;
    public int? Prefix;
    public bool? Automatic;
    public bool MultipleManualAddresses;

    public override string ToString() {
        string mode = Automatic.HasValue ? (Automatic.Value ? "DHCP" : "Fixo") : "";
        string subnet = Prefix.HasValue && Addresses == CurrentIP ? "/" + Prefix.Value : "";
        return String.Join("    ", new[] { Token, Mac, Addresses + subnet, mode }.Where(v => !String.IsNullOrWhiteSpace(v)));
    }

    public static int? ParseMask(string text) {
        IPAddress ip;
        if (!IPAddress.TryParse(text, out ip) || ip.AddressFamily != AddressFamily.InterNetwork || ip.ToString() != text) return null;
        int prefix = 0;
        bool zeroSeen = false;
        foreach (byte octet in ip.GetAddressBytes()) {
            for (int bit = 7; bit >= 0; bit--) {
                if ((octet & (1 << bit)) == 0) zeroSeen = true;
                else if (zeroSeen) return null;
                else prefix++;
            }
        }
        return prefix;
    }

    public static Port FromOnvif(XElement n) {
        var cfg = n.Element(Net.T+"IPv4").Element(Net.T+"Config");
        var port = new Port { Token = (string)n.Attribute("token"), Mac = (string)n.Descendants(Net.T+"HwAddress").FirstOrDefault() };
        if (cfg == null) return port;
        string dhcp = (string)cfg.Element(Net.T+"DHCP");
        if (dhcp == "true" || dhcp == "1") port.Automatic = true;
        if (dhcp == "false" || dhcp == "0") port.Automatic = false;
        var entries = cfg.Elements().Where(e => e.Element(Net.T+"Address") != null).ToArray();
        port.MultipleManualAddresses = entries.Count(e => e.Name == Net.T+"Manual") > 1;
        var current = entries.FirstOrDefault(e => e.Name == Net.T+(port.Automatic == true ? "FromDHCP" : "Manual")) ?? entries.FirstOrDefault();
        port.Addresses = String.Join(", ", entries.Select(e => (string)e.Element(Net.T+"Address") + "/" + (string)e.Element(Net.T+"PrefixLength")));
        if (current != null) {
            port.CurrentIP = (string)current.Element(Net.T+"Address");
            int prefix;
            if (int.TryParse((string)current.Element(Net.T+"PrefixLength"), out prefix) && prefix >= 1 && prefix <= 32) port.Prefix = prefix;
        }
        return port;
    }
}

