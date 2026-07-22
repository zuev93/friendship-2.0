use core::sync::atomic::{AtomicBool, AtomicI16, Ordering};

use embassy_usb::class::uac1::terminal_type::TerminalType;
use embassy_usb::class::uac1::SampleWidth;
use embassy_usb::control::{InResponse, OutResponse, Recipient, Request, RequestType};
use embassy_usb::descriptor::{SynchronizationType, UsageType};
use embassy_usb::driver::{Driver, Endpoint, EndpointError, EndpointIn, EndpointType};
use embassy_usb::types::InterfaceNumber;
use embassy_usb::{Builder, Handler};

const USB_AUDIO_CLASS: u8 = 0x01;
const USB_AUDIOCONTROL_SUBCLASS: u8 = 0x01;
const USB_AUDIOSTREAMING_SUBCLASS: u8 = 0x02;
const PROTOCOL_NONE: u8 = 0x00;
const CS_INTERFACE: u8 = 0x24;
const CS_ENDPOINT: u8 = 0x25;
const ADC_VERSION: u16 = 0x0100;
const HEADER_SUBTYPE: u8 = 0x01;
const INPUT_TERMINAL: u8 = 0x02;
const OUTPUT_TERMINAL: u8 = 0x03;
const FEATURE_UNIT: u8 = 0x06;
const AS_GENERAL: u8 = 0x01;
const FORMAT_TYPE: u8 = 0x02;
const FORMAT_TYPE_I: u8 = 0x01;
const EP_GENERAL: u8 = 0x01;
const PCM: u16 = 0x0001;
const FU_CONTROL_UNDEFINED: u8 = 0x00;
const MUTE_CONTROL: u8 = 0x01;
const VOLUME_CONTROL: u8 = 0x02;
const SAMPLING_FREQ_CONTROL: u8 = 0x01;
const SET_CUR: u8 = 0x01;
const GET_CUR: u8 = 0x81;
const GET_MIN: u8 = 0x82;
const GET_MAX: u8 = 0x83;
const GET_RES: u8 = 0x84;

const INPUT_UNIT_ID: u8 = 0x01;
const FEATURE_UNIT_ID: u8 = 0x02;
const OUTPUT_UNIT_ID: u8 = 0x03;

const VOLUME_STEPS_PER_DB: i16 = 256;
const MIN_VOLUME_DB: i16 = -100;
const MAX_VOLUME_DB: i16 = 0;

const SAMPLE_RATE_HZ: u32 = 48_000;
const CHANNELS: u8 = 1;
const CHANNEL_CONFIG: u16 = 0x0001;

pub const MAX_PACKET_SIZE: u16 = 96;
pub const SAMPLES_PER_PACKET: usize = 48;

pub struct State {
    control: Option<Control>,
    shared: SharedControl,
}

impl State {
    pub const fn new() -> Self {
        Self {
            control: None,
            shared: SharedControl {
                muted: AtomicBool::new(false),
                volume_8q8_db: AtomicI16::new(0),
            },
        }
    }
}

struct SharedControl {
    muted: AtomicBool,
    volume_8q8_db: AtomicI16,
}

pub struct Stream<'d, D: Driver<'d>> {
    ep: D::EndpointIn,
}

impl<'d, D: Driver<'d>> Stream<'d, D> {
    pub async fn write_packet(&mut self, data: &[u8]) -> Result<(), EndpointError> {
        self.ep.write(data).await
    }

    pub async fn wait_connection(&mut self) {
        self.ep.wait_enabled().await;
    }
}

pub struct ControlMonitor {
    shared: &'static SharedControl,
}

impl ControlMonitor {
    pub fn muted(&self) -> bool {
        self.shared.muted.load(Ordering::Relaxed)
    }
}

pub struct Microphone;

impl Microphone {
    pub fn new<'d, D: Driver<'d>>(
        builder: &mut Builder<'d, D>,
        state: &'static mut State,
    ) -> (Stream<'d, D>, ControlMonitor) {
        let mut func = builder.function(USB_AUDIO_CLASS, USB_AUDIOCONTROL_SUBCLASS, PROTOCOL_NONE);

        let mut iface_ctrl = func.interface();
        let control_interface = iface_ctrl.interface_number();
        let streaming_interface = u8::from(control_interface) + 1;

        {
            let mut alt =
                iface_ctrl.alt_setting(USB_AUDIO_CLASS, USB_AUDIOCONTROL_SUBCLASS, PROTOCOL_NONE, None);

            let terminal_type: u16 = TerminalType::InMicrophone.into();
            let input_terminal = [
                INPUT_TERMINAL,
                INPUT_UNIT_ID,
                terminal_type as u8,
                (terminal_type >> 8) as u8,
                0x00,
                CHANNELS,
                CHANNEL_CONFIG as u8,
                (CHANNEL_CONFIG >> 8) as u8,
                0x00,
                0x00,
            ];

            let controls = MUTE_CONTROL | VOLUME_CONTROL;
            let feature_unit = [
                FEATURE_UNIT,
                FEATURE_UNIT_ID,
                INPUT_UNIT_ID,
                1,
                FU_CONTROL_UNDEFINED,
                controls,
                0x00,
            ];

            let out_type: u16 = TerminalType::UsbStreaming.into();
            let output_terminal = [
                OUTPUT_TERMINAL,
                OUTPUT_UNIT_ID,
                out_type as u8,
                (out_type >> 8) as u8,
                0x00,
                FEATURE_UNIT_ID,
                0x00,
            ];

            const AC_HDR: usize = 2;
            const IF_DESC: usize = 7;
            let total = IF_DESC
                + AC_HDR
                + input_terminal.len()
                + AC_HDR
                + feature_unit.len()
                + AC_HDR
                + output_terminal.len()
                + AC_HDR;

            let header = [
                HEADER_SUBTYPE,
                ADC_VERSION as u8,
                (ADC_VERSION >> 8) as u8,
                total as u8,
                (total >> 8) as u8,
                0x01,
                streaming_interface,
            ];

            alt.descriptor(CS_INTERFACE, &header);
            alt.descriptor(CS_INTERFACE, &input_terminal);
            alt.descriptor(CS_INTERFACE, &feature_unit);
            alt.descriptor(CS_INTERFACE, &output_terminal);
        }

        let mut iface_stream = func.interface();
        {
            let _alt =
                iface_stream.alt_setting(USB_AUDIO_CLASS, USB_AUDIOSTREAMING_SUBCLASS, PROTOCOL_NONE, None);
        }

        let ep_addr;
        let streaming_ep;
        {
            let mut alt =
                iface_stream.alt_setting(USB_AUDIO_CLASS, USB_AUDIOSTREAMING_SUBCLASS, PROTOCOL_NONE, None);

            alt.descriptor(
                CS_INTERFACE,
                &[
                    AS_GENERAL,
                    OUTPUT_UNIT_ID,
                    0x01,
                    PCM as u8,
                    (PCM >> 8) as u8,
                ],
            );

            let sample_width = SampleWidth::Width2Byte;
            let format = [
                FORMAT_TYPE,
                FORMAT_TYPE_I,
                CHANNELS,
                sample_width as u8,
                sample_width.in_bit() as u8,
                0x01,
                (SAMPLE_RATE_HZ & 0xFF) as u8,
                ((SAMPLE_RATE_HZ >> 8) & 0xFF) as u8,
                ((SAMPLE_RATE_HZ >> 16) & 0xFF) as u8,
            ];
            alt.descriptor(CS_INTERFACE, &format);

            streaming_ep = alt.alloc_endpoint_in(EndpointType::Isochronous, None, MAX_PACKET_SIZE, 1);
            ep_addr = streaming_ep.info().addr;

            alt.endpoint_descriptor(
                streaming_ep.info(),
                SynchronizationType::Synchronous,
                UsageType::DataEndpoint,
                &[
                    0x00,
                    0x00,
                ],
            );

            alt.descriptor(
                CS_ENDPOINT,
                &[
                    EP_GENERAL,
                    0x00,
                    0x02,
                    0x00,
                    0x00,
                ],
            );
        }

        drop(func);

        state.control = Some(Control {
            shared: &state.shared,
            control_interface,
            streaming_endpoint_address: ep_addr.into(),
        });
        builder.handler(state.control.as_mut().unwrap());

        (
            Stream { ep: streaming_ep },
            ControlMonitor {
                shared: &state.shared,
            },
        )
    }
}

struct Control {
    shared: &'static SharedControl,
    control_interface: InterfaceNumber,
    streaming_endpoint_address: u8,
}

impl Handler for Control {
    fn control_out(&mut self, req: Request, data: &[u8]) -> Option<OutResponse> {
        if req.request_type != RequestType::Class {
            return None;
        }

        match req.recipient {
            Recipient::Interface => {
                let interface_number = req.index as u8;
                if interface_number != self.control_interface.into() {
                    return None;
                }

                let entity_index = (req.index >> 8) as u8;
                let control_unit = (req.value >> 8) as u8;
                let channel_index = req.value as u8;

                if entity_index != FEATURE_UNIT_ID {
                    return Some(OutResponse::Rejected);
                }
                if req.request != SET_CUR {
                    return Some(OutResponse::Rejected);
                }
                if channel_index > 1 {
                    return Some(OutResponse::Rejected);
                }

                match control_unit {
                    MUTE_CONTROL => {
                        if data.is_empty() {
                            return Some(OutResponse::Rejected);
                        }
                        self.shared.muted.store(data[0] != 0, Ordering::Relaxed);
                        Some(OutResponse::Accepted)
                    }
                    VOLUME_CONTROL => {
                        if data.len() < 2 {
                            return Some(OutResponse::Rejected);
                        }
                        let vol = i16::from_le_bytes([data[0], data[1]]);
                        self.shared.volume_8q8_db.store(vol, Ordering::Relaxed);
                        Some(OutResponse::Accepted)
                    }
                    _ => Some(OutResponse::Rejected),
                }
            }
            Recipient::Endpoint => {
                let endpoint_address = req.index as u8;
                if endpoint_address != self.streaming_endpoint_address {
                    return None;
                }
                let control_selector = (req.value >> 8) as u8;
                if control_selector != SAMPLING_FREQ_CONTROL {
                    return Some(OutResponse::Rejected);
                }
                Some(OutResponse::Accepted)
            }
            _ => None,
        }
    }

    fn control_in<'a>(&'a mut self, req: Request, buf: &'a mut [u8]) -> Option<InResponse<'a>> {
        if req.request_type != RequestType::Class {
            return None;
        }

        match req.recipient {
            Recipient::Interface => {
                let interface_number = req.index as u8;
                if interface_number != self.control_interface.into() {
                    return None;
                }

                let entity_index = (req.index >> 8) as u8;
                let control_unit = (req.value >> 8) as u8;
                let channel_index = req.value as u8;

                if entity_index != FEATURE_UNIT_ID {
                    return Some(InResponse::Rejected);
                }
                if channel_index > 1 {
                    return Some(InResponse::Rejected);
                }

                match req.request {
                    GET_CUR => match control_unit {
                        MUTE_CONTROL => {
                            buf[0] = self.shared.muted.load(Ordering::Relaxed) as u8;
                            Some(InResponse::Accepted(&buf[..1]))
                        }
                        VOLUME_CONTROL => {
                            let vol = self.shared.volume_8q8_db.load(Ordering::Relaxed);
                            buf[0] = vol as u8;
                            buf[1] = (vol >> 8) as u8;
                            Some(InResponse::Accepted(&buf[..2]))
                        }
                        _ => Some(InResponse::Rejected),
                    },
                    GET_MIN => match control_unit {
                        VOLUME_CONTROL => {
                            let min = MIN_VOLUME_DB * VOLUME_STEPS_PER_DB;
                            buf[0] = min as u8;
                            buf[1] = (min >> 8) as u8;
                            Some(InResponse::Accepted(&buf[..2]))
                        }
                        _ => Some(InResponse::Rejected),
                    },
                    GET_MAX => match control_unit {
                        VOLUME_CONTROL => {
                            let max = MAX_VOLUME_DB * VOLUME_STEPS_PER_DB;
                            buf[0] = max as u8;
                            buf[1] = (max >> 8) as u8;
                            Some(InResponse::Accepted(&buf[..2]))
                        }
                        _ => Some(InResponse::Rejected),
                    },
                    GET_RES => match control_unit {
                        VOLUME_CONTROL => {
                            buf[0] = VOLUME_STEPS_PER_DB as u8;
                            buf[1] = (VOLUME_STEPS_PER_DB >> 8) as u8;
                            Some(InResponse::Accepted(&buf[..2]))
                        }
                        _ => Some(InResponse::Rejected),
                    },
                    _ => Some(InResponse::Rejected),
                }
            }
            Recipient::Endpoint => {
                let endpoint_address = req.index as u8;
                if endpoint_address != self.streaming_endpoint_address {
                    return None;
                }
                let control_selector = (req.value >> 8) as u8;
                if control_selector != SAMPLING_FREQ_CONTROL {
                    return Some(InResponse::Rejected);
                }
                match req.request {
                    GET_CUR | GET_MIN | GET_MAX | GET_RES => {
                        buf[0] = (SAMPLE_RATE_HZ & 0xFF) as u8;
                        buf[1] = ((SAMPLE_RATE_HZ >> 8) & 0xFF) as u8;
                        buf[2] = ((SAMPLE_RATE_HZ >> 16) & 0xFF) as u8;
                        Some(InResponse::Accepted(&buf[..3]))
                    }
                    _ => Some(InResponse::Rejected),
                }
            }
            _ => None,
        }
    }
}
