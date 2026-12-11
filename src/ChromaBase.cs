using System;

namespace RazerLite
{
    /// <summary>The 90-byte Razer report (same layout as OpenRazer's struct razer_report).</summary>
    internal class RazerReport
    {
        public byte status;
        public byte transaction_id;
        public ushort remaining_packets;
        public byte protocol_type;
        public byte data_size;
        public byte command_class;
        public byte command_id;
        public byte[] arguments = new byte[80];
        public byte crc;
        public byte reserved;

        /// <summary>91 bytes for HidD_SetFeature: report id 0 followed by the report.</summary>
        public byte[] ToFeature()
        {
            var buf = new byte[91];
            buf[1] = status;
            buf[2] = transaction_id;
            buf[3] = (byte)(remaining_packets >> 8);
            buf[4] = (byte)remaining_packets;
            buf[5] = protocol_type;
            buf[6] = data_size;
            buf[7] = command_class;
            buf[8] = command_id;
            Array.Copy(arguments, 0, buf, 9, 80);
            byte c = 0;
            for (int i = 3; i <= 88; i++) c ^= buf[i]; // XOR of report bytes 2..87
            buf[89] = c;
            return buf;
        }
    }

    internal struct RazerRgb
    {
        public byte r, g, b;
        public RazerRgb(byte r, byte g, byte b) { this.r = r; this.g = g; this.b = b; }

        public static RazerRgb Parse(string hex)
        {
            hex = (hex ?? "").TrimStart('#');
            if (hex.Length != 6) return new RazerRgb(0x44, 0xD6, 0x2C);
            return new RazerRgb(Convert.ToByte(hex.Substring(0, 2), 16), Convert.ToByte(hex.Substring(2, 2), 16), Convert.ToByte(hex.Substring(4, 2), 16));
        }
    }

    internal static partial class Chroma
    {
        static RazerReport GetRazerReport(byte commandClass, byte commandId, byte dataSize)
        {
            return new RazerReport { command_class = commandClass, command_id = commandId, data_size = dataSize };
        }

        static byte Clamp(byte v, int lo, int hi) { return (byte)Math.Max(lo, Math.Min(hi, (int)v)); }
        static ushort Clamp(ushort v, int lo, int hi) { return (ushort)Math.Max(lo, Math.Min(hi, (int)v)); }
        static uint Clamp(uint v, int lo, int hi) { return (uint)Math.Max(lo, Math.Min(hi, (int)v)); }
        static int Clamp(int v, int lo, int hi) { return Math.Max(lo, Math.Min(hi, v)); }

        /// <summary>Hand-written: the C version takes a pointer to a DPI array.</summary>
        public static RazerReport razer_chroma_misc_set_dpi_stages(byte variable_storage, byte count, byte active_stage, ushort[] dpi)
        {
            var report = GetRazerReport(0x04, 0x06, 0x26);
            report.arguments[0] = variable_storage;
            report.arguments[1] = active_stage;
            report.arguments[2] = count;
            int o = 3;
            for (int i = 0; i < count; i++)
            {
                report.arguments[o++] = (byte)i;
                report.arguments[o++] = (byte)(dpi[i * 2] >> 8);
                report.arguments[o++] = (byte)dpi[i * 2];
                report.arguments[o++] = (byte)(dpi[i * 2 + 1] >> 8);
                report.arguments[o++] = (byte)dpi[i * 2 + 1];
                report.arguments[o++] = 0;
                report.arguments[o++] = 0;
            }
            return report;
        }
    }
}
