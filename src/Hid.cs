using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

namespace RazerLite
{
    internal static class NativeHid
    {
        public const uint DIGCF_PRESENT = 0x02;
        public const uint DIGCF_DEVICEINTERFACE = 0x10;

        [StructLayout(LayoutKind.Sequential)]
        public struct SP_DEVICE_INTERFACE_DATA
        {
            public int cbSize;
            public Guid InterfaceClassGuid;
            public int Flags;
            public IntPtr Reserved;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct HIDD_ATTRIBUTES
        {
            public int Size;
            public ushort VendorID;
            public ushort ProductID;
            public ushort VersionNumber;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct HIDP_CAPS
        {
            public ushort Usage;
            public ushort UsagePage;
            public ushort InputReportByteLength;
            public ushort OutputReportByteLength;
            public ushort FeatureReportByteLength;
            [MarshalAs(UnmanagedType.ByValArray, SizeConst = 17)]
            public ushort[] Reserved;
            public ushort NumberLinkCollectionNodes;
            public ushort NumberInputButtonCaps;
            public ushort NumberInputValueCaps;
            public ushort NumberInputDataIndices;
            public ushort NumberOutputButtonCaps;
            public ushort NumberOutputValueCaps;
            public ushort NumberOutputDataIndices;
            public ushort NumberFeatureButtonCaps;
            public ushort NumberFeatureValueCaps;
            public ushort NumberFeatureDataIndices;
        }

        [DllImport("hid.dll", CharSet = CharSet.Unicode)]
        public static extern bool HidD_GetProductString(SafeFileHandle h, System.Text.StringBuilder buf, int len);

        [DllImport("hid.dll")]
        public static extern void HidD_GetHidGuid(out Guid hidGuid);

        [DllImport("hid.dll", SetLastError = true)]
        public static extern bool HidD_GetAttributes(SafeFileHandle h, ref HIDD_ATTRIBUTES attr);

        [DllImport("hid.dll", SetLastError = true)]
        public static extern bool HidD_GetPreparsedData(SafeFileHandle h, out IntPtr data);

        [DllImport("hid.dll")]
        public static extern bool HidD_FreePreparsedData(IntPtr data);

        [DllImport("hid.dll")]
        public static extern int HidP_GetCaps(IntPtr data, out HIDP_CAPS caps);

        [DllImport("hid.dll", SetLastError = true)]
        public static extern bool HidD_SetFeature(SafeFileHandle h, byte[] buf, int len);

        [DllImport("hid.dll", SetLastError = true)]
        public static extern bool HidD_GetFeature(SafeFileHandle h, byte[] buf, int len);

        [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern IntPtr SetupDiGetClassDevsW(ref Guid classGuid, IntPtr enumerator, IntPtr hwnd, uint flags);

        [DllImport("setupapi.dll", SetLastError = true)]
        public static extern bool SetupDiEnumDeviceInterfaces(IntPtr set, IntPtr devInfo, ref Guid g, uint index, ref SP_DEVICE_INTERFACE_DATA data);

        [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern bool SetupDiGetDeviceInterfaceDetailW(IntPtr set, ref SP_DEVICE_INTERFACE_DATA data, IntPtr detail, int detailSize, out int required, IntPtr devInfo);

        [DllImport("setupapi.dll")]
        public static extern bool SetupDiDestroyDeviceInfoList(IntPtr set);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern SafeFileHandle CreateFileW(string name, uint access, uint share, IntPtr sec, uint disposition, uint flags, IntPtr template);
    }

    internal class HidInfo
    {
        public string Path;

        /// <summary>Bluetooth HID shows up with the HID service UUID (classic 0x1124, BLE 0x1812) or a BTH enumerator in its path.</summary>
        public bool IsBluetooth
        {
            get
            {
                string p = (Path ?? "").ToLowerInvariant();
                return p.Contains("{00001124-0000-1000-8000-00805f9b34fb}") || p.Contains("{00001812-0000-1000-8000-00805f9b34fb}")
                    || p.Contains("bthenum") || p.Contains("bthledevice") || p.Contains("vid&02") || p.Contains("vid&01");
            }
        }
        public ushort Vid;
        public ushort Pid;
        public int FeatureLength;
        public ushort UsagePage;
        public ushort Usage;
        public string Product;
        public int InputLength;
        public int OutputLength;
    }

    internal static class HidEnumerator
    {
        public static SafeFileHandle Open(string path)
        {
            // Access 0 is enough for feature reports, even while Windows holds the mouse open exclusively.
            return NativeHid.CreateFileW(path, 0, 3 /*share read|write*/, IntPtr.Zero, 3 /*OPEN_EXISTING*/, 0, IntPtr.Zero);
        }

        /// <param name="vid">Vendor id, or 0 for every HID device.</param>
        public static List<HidInfo> List(ushort vid)
        {
            var result = new List<HidInfo>();
            Guid g;
            NativeHid.HidD_GetHidGuid(out g);
            IntPtr set = NativeHid.SetupDiGetClassDevsW(ref g, IntPtr.Zero, IntPtr.Zero, NativeHid.DIGCF_PRESENT | NativeHid.DIGCF_DEVICEINTERFACE);
            if (set == IntPtr.Zero || set == new IntPtr(-1)) return result;
            try
            {
                for (uint i = 0; ; i++)
                {
                    var did = new NativeHid.SP_DEVICE_INTERFACE_DATA();
                    did.cbSize = Marshal.SizeOf(typeof(NativeHid.SP_DEVICE_INTERFACE_DATA));
                    if (!NativeHid.SetupDiEnumDeviceInterfaces(set, IntPtr.Zero, ref g, i, ref did)) break;

                    int req;
                    NativeHid.SetupDiGetDeviceInterfaceDetailW(set, ref did, IntPtr.Zero, 0, out req, IntPtr.Zero);
                    if (req <= 0) continue;
                    IntPtr buf = Marshal.AllocHGlobal(req);
                    string path = null;
                    try
                    {
                        Marshal.WriteInt32(buf, IntPtr.Size == 8 ? 8 : 6);
                        if (NativeHid.SetupDiGetDeviceInterfaceDetailW(set, ref did, buf, req, out req, IntPtr.Zero))
                            path = Marshal.PtrToStringUni(new IntPtr(buf.ToInt64() + 4));
                    }
                    finally { Marshal.FreeHGlobal(buf); }
                    if (path == null) continue;
                    // Quick VID filter on the path before opening the device. USB paths say "vid_1532",
                    // Bluetooth paths "vid&021532" (classic) or "vid&011532"; the attributes check below is the real test.
                    string v4 = vid.ToString("x4");
                    if (vid != 0 && path.IndexOf("vid_" + v4, StringComparison.OrdinalIgnoreCase) < 0 &&
                        path.IndexOf("vid&02" + v4, StringComparison.OrdinalIgnoreCase) < 0 &&
                        path.IndexOf("vid&01" + v4, StringComparison.OrdinalIgnoreCase) < 0) continue;

                    using (var h = Open(path))
                    {
                        if (h.IsInvalid) continue;
                        var attr = new NativeHid.HIDD_ATTRIBUTES();
                        attr.Size = Marshal.SizeOf(typeof(NativeHid.HIDD_ATTRIBUTES));
                        if (!NativeHid.HidD_GetAttributes(h, ref attr) || (vid != 0 && attr.VendorID != vid)) continue;
                        var info = new HidInfo { Path = path, Vid = attr.VendorID, Pid = attr.ProductID };
                        var sb = new System.Text.StringBuilder(128);
                        if (NativeHid.HidD_GetProductString(h, sb, sb.Capacity * 2)) info.Product = sb.ToString();
                        IntPtr pp;
                        if (NativeHid.HidD_GetPreparsedData(h, out pp))
                        {
                            NativeHid.HIDP_CAPS caps;
                            NativeHid.HidP_GetCaps(pp, out caps);
                            info.FeatureLength = caps.FeatureReportByteLength;
                            info.UsagePage = caps.UsagePage;
                            info.Usage = caps.Usage;
                            info.InputLength = caps.InputReportByteLength;
                            info.OutputLength = caps.OutputReportByteLength;
                            NativeHid.HidD_FreePreparsedData(pp);
                        }
                        result.Add(info);
                    }
                }
            }
            finally { NativeHid.SetupDiDestroyDeviceInfoList(set); }
            return result;
        }
    }
}
