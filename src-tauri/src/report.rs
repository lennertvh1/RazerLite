//! The 90-byte Razer report, laid out exactly like OpenRazer's `struct razer_report`.

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RazerRgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RazerRgb {
    pub const GREEN: RazerRgb = RazerRgb { r: 0x44, g: 0xD6, b: 0x2C };

    /// "44D62C" or "#44d62c"; anything else gives Razer green.
    pub fn parse(hex: &str) -> RazerRgb {
        let h = hex.trim_start_matches('#');
        if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
            return RazerRgb::GREEN;
        }
        let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
        RazerRgb { r: byte(0), g: byte(2), b: byte(4) }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RazerReport {
    pub status: u8,
    pub transaction_id: u8,
    pub remaining_packets: u16,
    pub protocol_type: u8,
    pub data_size: u8,
    pub command_class: u8,
    pub command_id: u8,
    pub arguments: [u8; 80],
    pub crc: u8,
    pub reserved: u8,
}

const _: () = assert!(std::mem::size_of::<RazerReport>() == 90);

impl RazerReport {
    /// 91 bytes for a HID feature report: report id 0, then the report with its XOR checksum.
    pub fn to_feature(&self) -> [u8; 91] {
        let mut buf = [0u8; 91];
        buf[1] = self.status;
        buf[2] = self.transaction_id;
        // remaining_packets is big-endian on the wire; the builders always leave it at 0.
        buf[3] = (self.remaining_packets >> 8) as u8;
        buf[4] = self.remaining_packets as u8;
        buf[5] = self.protocol_type;
        buf[6] = self.data_size;
        buf[7] = self.command_class;
        buf[8] = self.command_id;
        buf[9..89].copy_from_slice(&self.arguments);
        let mut crc = 0u8;
        for b in &buf[3..=88] {
            crc ^= b;
        }
        buf[89] = crc;
        buf
    }
}
