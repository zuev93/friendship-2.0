pub const PACKET_SIZE: usize = 256;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PacketType {
    Idle = 0x00,
    ButtonEvent = 0x01,
    EncoderEvent = 0x02,
    HeadphonesEvent = 0x04,
    LedCommand = 0x10,
    Wm8940Command = 0x12,
    Wm8940Status = 0x13,
    RadioStateCommand = 0x15,
    WaterfallLineCommand = 0x16,
    MenuCommand = 0x17,
    FrontStatsEvent = 0x05,
    Heartbeat = 0x06,
    MenuStateEvent = 0x07,
    CrashInfoCommand = 0x18,
    PowerMenuData = 0x19,
    LogEvent = 0x1A,
    BsodEvent = 0x1B,
    FwUiCommand = 0x1C,
    FwBegin = 0x20,
    FwData = 0x21,
    FwCommit = 0x22,
    FwAbort = 0x23,
    FwStatus = 0x24,
    FwInfo = 0x25,
}

impl PacketType {
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0x00 => Some(PacketType::Idle),
            0x01 => Some(PacketType::ButtonEvent),
            0x02 => Some(PacketType::EncoderEvent),
            0x04 => Some(PacketType::HeadphonesEvent),
            0x05 => Some(PacketType::FrontStatsEvent),
            0x06 => Some(PacketType::Heartbeat),
            0x07 => Some(PacketType::MenuStateEvent),
            0x10 => Some(PacketType::LedCommand),
            0x12 => Some(PacketType::Wm8940Command),
            0x13 => Some(PacketType::Wm8940Status),
            0x15 => Some(PacketType::RadioStateCommand),
            0x16 => Some(PacketType::WaterfallLineCommand),
            0x17 => Some(PacketType::MenuCommand),
            0x18 => Some(PacketType::CrashInfoCommand),
            0x19 => Some(PacketType::PowerMenuData),
            0x1A => Some(PacketType::LogEvent),
            0x1B => Some(PacketType::BsodEvent),
            0x1C => Some(PacketType::FwUiCommand),
            0x20 => Some(PacketType::FwBegin),
            0x21 => Some(PacketType::FwData),
            0x22 => Some(PacketType::FwCommit),
            0x23 => Some(PacketType::FwAbort),
            0x24 => Some(PacketType::FwStatus),
            0x25 => Some(PacketType::FwInfo),
            _ => None,
        }
    }

    pub fn is_front_event(self) -> bool {
        matches!(
            self,
            PacketType::ButtonEvent
                | PacketType::EncoderEvent
                | PacketType::HeadphonesEvent
                | PacketType::MenuStateEvent
                | PacketType::FrontStatsEvent
                | PacketType::LogEvent
                | PacketType::BsodEvent
                | PacketType::Wm8940Status
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Packet {
    pub data: [u8; PACKET_SIZE],
}

impl Packet {
    pub const fn new() -> Self {
        Self {
            data: [0; PACKET_SIZE],
        }
    }

    pub fn packet_type(&self) -> Option<PacketType> {
        PacketType::from_u8(self.data[0])
    }

    pub fn set_type(&mut self, packet_type: PacketType) {
        self.data[0] = packet_type as u8;
    }

    pub fn payload(&self) -> &[u8] {
        &self.data[1..]
    }

    pub fn payload_mut(&mut self) -> &mut [u8] {
        &mut self.data[1..]
    }
}

impl Default for Packet {
    fn default() -> Self {
        Self::new()
    }
}

pub trait PacketSerializable: Sized {
    const PACKET_TYPE: PacketType;

    fn write_payload(&self, payload: &mut [u8]);
    fn read_payload(payload: &[u8]) -> Option<Self>;

    fn serialize(&self, packet: &mut Packet) {
        packet.set_type(Self::PACKET_TYPE);
        self.write_payload(packet.payload_mut());
    }

    fn deserialize(packet: &Packet) -> Option<Self> {
        if packet.packet_type() != Some(Self::PACKET_TYPE) {
            return None;
        }
        Self::read_payload(packet.payload())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_events_are_routed_and_link_traffic_is_not() {
        for t in [
            PacketType::ButtonEvent,
            PacketType::EncoderEvent,
            PacketType::HeadphonesEvent,
            PacketType::MenuStateEvent,
            PacketType::FrontStatsEvent,
            PacketType::LogEvent,
            PacketType::BsodEvent,
            PacketType::Wm8940Status,
        ] {
            assert!(t.is_front_event());
        }
        for t in [
            PacketType::Idle,
            PacketType::Heartbeat,
            PacketType::FwStatus,
            PacketType::FwInfo,
            PacketType::LedCommand,
            PacketType::RadioStateCommand,
        ] {
            assert!(!t.is_front_event());
        }
    }
}
