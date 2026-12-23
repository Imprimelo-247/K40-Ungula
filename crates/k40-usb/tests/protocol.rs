//! Tests of the send protocol with a simulated controller board.

use std::collections::VecDeque;

use k40_usb::{
    ESTOP, HELLO, RESPONSE_BUFFER_FULL, RESPONSE_CRC_ERROR, RESPONSE_OK,
    RESPONSE_TASK_COMPLETE, SendEvent, SendOptions, Sender, Transport, UsbError, build_packets,
    m3_info_packet, one_wire_crc, pulse_packets, pwm_register_packet, serial_challenge_packet,
};

#[derive(Default)]
struct MockBoard {
    /// Status reported after each accepted data packet (default `OK`).
    status_queue: VecDeque<u8>,
    /// Response to a hello when no packet status is pending (`None` = timeout).
    idle_queue: VecDeque<Option<u8>>,
    pending_status: Option<u8>,
    pending: Option<Vec<u8>>,
    fail_writes: usize,
    write_attempts: Vec<Vec<u8>>,
    packets: Vec<Vec<u8>>,
    commands: Vec<Vec<u8>>,
    reopen_count: usize,
}

impl Transport for MockBoard {
    fn write_packet(&mut self, packet: &[u8]) -> Result<(), UsbError> {
        if packet == ESTOP {
            self.commands.push(packet.to_vec());
            return Ok(());
        }
        if packet == HELLO {
            let code = match self.pending_status.take() {
                Some(code) => code,
                None => match self.idle_queue.pop_front() {
                    Some(Some(code)) => code,
                    Some(None) => {
                        self.pending = None;
                        return Ok(());
                    }
                    None => RESPONSE_OK,
                },
            };
            self.pending = Some(vec![0xFF, code, 0x6F, 0x08, 0x13, 0x00]);
            return Ok(());
        }
        if packet.len() == 34 && packet[0] == 166 {
            self.write_attempts.push(packet.to_vec());
            if self.fail_writes > 0 {
                self.fail_writes -= 1;
                return Err(UsbError::Usb("timeout".to_string()));
            }
            assert_eq!(
                packet[33],
                one_wire_crc(&packet[1..32]),
                "the host sent a packet with a bad CRC"
            );
            self.packets.push(packet.to_vec());
            self.pending_status = Some(self.status_queue.pop_front().unwrap_or(RESPONSE_OK));
            return Ok(());
        }
        self.commands.push(packet.to_vec());
        Ok(())
    }

    fn read_response(&mut self, buf: &mut [u8]) -> Result<usize, UsbError> {
        match self.pending.take() {
            Some(bytes) => {
                let n = bytes.len().min(buf.len());
                buf[..n].copy_from_slice(&bytes[..n]);
                Ok(n)
            }
            None => Err(UsbError::Usb("timeout".to_string())),
        }
    }

    fn reopen(&mut self) -> Result<(), UsbError> {
        self.reopen_count += 1;
        Ok(())
    }
}

fn run(
    board: &mut MockBoard,
    data: &[u8],
    options: SendOptions,
    stop: &dyn Fn() -> bool,
) -> (Result<(), UsbError>, Vec<SendEvent>) {
    let mut events = Vec::new();
    let result = {
        let mut on_event = |event: SendEvent| events.push(event);
        let mut sender = Sender {
            transport: board,
            n_timeouts: 10,
            stop,
            on_event: &mut on_event,
        };
        sender.send_data(data, &options)
    };
    (result, events)
}

fn job(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 37 + 11) as u8).collect()
}

#[test]
fn sends_all_packets_in_order() {
    let data = job(100);
    let expected = build_packets(&data, 1);
    assert_eq!(expected.len(), 4);
    let mut board = MockBoard::default();
    let (result, events) = run(&mut board, &data, SendOptions::default(), &|| false);
    assert_eq!(result, Ok(()));
    assert_eq!(board.packets, expected.iter().map(|p| p.to_vec()).collect::<Vec<_>>());
    assert!(board.commands.is_empty());
    assert_eq!(events.first(), Some(&SendEvent::Ready));
    assert_eq!(events.last(), Some(&SendEvent::Sending(100)));
    assert_eq!(
        events.iter().filter(|e| matches!(e, SendEvent::Sending(_))).count(),
        expected.len()
    );
}

#[test]
fn resends_packet_after_crc_error() {
    let data = job(100);
    let expected = build_packets(&data, 1);
    let mut board = MockBoard::default();
    board.status_queue.push_back(RESPONSE_CRC_ERROR);
    let (result, events) = run(&mut board, &data, SendOptions::default(), &|| false);
    assert_eq!(result, Ok(()));
    assert_eq!(board.packets.len(), expected.len() + 1);
    assert_eq!(board.packets[0], board.packets[1]);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SendEvent::Message(m) if m.contains("CRC")))
    );
}

#[test]
fn waits_when_buffer_is_full() {
    let data = job(100);
    let expected = build_packets(&data, 1);
    let mut board = MockBoard::default();
    board.idle_queue.push_back(Some(RESPONSE_BUFFER_FULL));
    board.idle_queue.push_back(Some(RESPONSE_OK));
    let (result, events) = run(&mut board, &data, SendOptions::default(), &|| false);
    assert_eq!(result, Ok(()));
    assert_eq!(board.packets, expected.iter().map(|p| p.to_vec()).collect::<Vec<_>>());
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SendEvent::Message(m) if m.contains("búfer")))
    );
}

#[test]
fn retries_after_usb_timeout() {
    let data = job(100);
    let expected = build_packets(&data, 1);
    let mut board = MockBoard::default();
    board.fail_writes = 1;
    let (result, events) = run(&mut board, &data, SendOptions::default(), &|| false);
    assert_eq!(result, Ok(()));
    assert_eq!(board.write_attempts.len(), expected.len() + 1);
    assert_eq!(board.packets, expected.iter().map(|p| p.to_vec()).collect::<Vec<_>>());
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SendEvent::Message(m) if m.contains("Tiempo de espera USB #2")))
    );
}

#[test]
fn stops_after_20_usb_timeouts_and_sends_estop() {
    let data = job(31);
    let mut board = MockBoard::default();
    board.fail_writes = 25;
    let (result, _events) = run(&mut board, &data, SendOptions::default(), &|| false);
    assert!(matches!(result, Err(UsbError::NoResponse(_))));
    assert_eq!(board.write_attempts.len(), 20);
    assert_eq!(board.reopen_count, 0);
    assert_eq!(board.commands, vec![ESTOP.to_vec()]);
}

#[test]
fn stops_after_10_crc_errors_and_sends_estop() {
    let data = job(40);
    let mut board = MockBoard::default();
    for _ in 0..12 {
        board.status_queue.push_back(RESPONSE_CRC_ERROR);
    }
    let (result, _events) = run(&mut board, &data, SendOptions::default(), &|| false);
    assert!(matches!(result, Err(UsbError::NoResponse(_))));
    assert_eq!(board.packets.len(), 10);
    assert_eq!(board.commands, vec![ESTOP.to_vec()]);
}

#[test]
fn waits_for_task_complete() {
    let data = job(40);
    let mut board = MockBoard::default();
    // One hello per packet, one OK in the wait loop, then TASK_COMPLETE.
    board.idle_queue.push_back(Some(RESPONSE_OK));
    board.idle_queue.push_back(Some(RESPONSE_OK));
    board.idle_queue.push_back(Some(RESPONSE_OK));
    board.idle_queue.push_back(Some(RESPONSE_TASK_COMPLETE));
    let options = SendOptions {
        passes: 1,
        wait_for_laser: true,
        ..SendOptions::default()
    };
    let (result, events) = run(&mut board, &data, options, &|| false);
    assert_eq!(result, Ok(()));
    assert!(events.contains(&SendEvent::Sending(100)));
    assert!(events.contains(&SendEvent::Waiting));
    assert_eq!(events.last(), Some(&SendEvent::Waiting));
}

#[test]
fn stop_sends_estop() {
    let data = job(40);
    let mut board = MockBoard::default();
    let (result, _events) = run(&mut board, &data, SendOptions::default(), &|| true);
    assert_eq!(result, Err(UsbError::Stopped));
    assert!(board.packets.is_empty());
    assert_eq!(board.commands, vec![ESTOP.to_vec()]);
}

#[test]
fn passes_change_footer_byte() {
    let data = job(61);
    let expected = build_packets(&data, 2);
    let mut board = MockBoard::default();
    let options = SendOptions {
        passes: 2,
        wait_for_laser: false,
        ..SendOptions::default()
    };
    let (result, _events) = run(&mut board, &data, options, &|| false);
    assert_eq!(result, Ok(()));
    assert_eq!(board.packets, expected.iter().map(|p| p.to_vec()).collect::<Vec<_>>());
}

#[test]
fn m3_pwm_and_pulse_packets_match_python() {
    // Values checked against `nano_library.py` 0.71: 50% -> int(500) = 1*254+246.
    let pwm = pwm_register_packet(50.0);
    assert_eq!(pwm.len(), 34);
    assert_eq!(&pwm[..8], &[166, 0, 65, 84, 49, 1, 246, 0]);
    assert_eq!(pwm[32], 166);
    assert_eq!(pwm[33], 11);
    assert_eq!(pwm[33], one_wire_crc(&pwm[1..32]));
    assert_eq!(pwm_register_packet(30.0)[33], 143);
    assert_eq!(pwm_register_packet(100.0)[33], 235);
    // 250 ms -> one AT0 packet with ms=250.
    let one = pulse_packets(50.0, 250);
    assert_eq!(one.len(), 1);
    assert_eq!(&one[0][..8], &[166, 0, 65, 84, 48, 1, 246, 250]);
    assert_eq!(one[0][33], 105);
    // 1000 ms -> the same sequence as the Python loop: 254, 254, 238 ms.
    let many = pulse_packets(50.0, 1000);
    let times: Vec<u8> = many.iter().map(|p| p[7]).collect();
    assert_eq!(times, vec![254, 254, 238]);
    for packet in &many {
        assert_eq!(packet[33], one_wire_crc(&packet[1..32]));
    }
}

#[test]
fn m3_info_packet_and_serial_challenge_match_meerk40t() {
    let info = m3_info_packet();
    assert_eq!(&info[..8], &[166, 0, 65, 84, 48, 49, 0, 0]);
    assert_eq!(info[32], 166);
    assert_eq!(info[33], one_wire_crc(&info[1..32]));

    // The serial is uppercased: MD5("ABC") = 902fbdd2b1df0c4f70b4a5d23525e932.
    let challenge = serial_challenge_packet("abc");
    assert_eq!(challenge[0], 166);
    assert_eq!(challenge[1], 0);
    assert_eq!(challenge[2], b'A');
    assert_eq!(
        &challenge[3..19],
        &[
            0x90, 0x2f, 0xbd, 0xd2, 0xb1, 0xdf, 0x0c, 0x4f, 0x70, 0xb4, 0xa5, 0xd2, 0x35, 0x25,
            0xe9, 0x32
        ]
    );
    assert!(challenge[19..32].iter().all(|b| *b == b'F'));
    assert_eq!(challenge[32], 166);
    assert_eq!(challenge[33], one_wire_crc(&challenge[1..32]));
    // The serial is not case sensitive.
    assert_eq!(serial_challenge_packet("ABC"), serial_challenge_packet("abc"));
}

#[test]
fn sender_sends_pulse_packets_and_sets_pwm_packet_crc() {
    let mut board = MockBoard::default();
    let result = {
        let mut on_event = |_event: SendEvent| {};
        let mut sender = Sender {
            transport: &mut board,
            n_timeouts: 10,
            stop: &|| false,
            on_event: &mut on_event,
        };
        sender.send_pulse(50.0, 250)
    };
    assert_eq!(result, Ok(()));
    assert_eq!(board.packets.len(), 1);
    assert_eq!(board.packets[0][7], 250);
}

#[test]
fn streaming_sends_the_same_packets() {
    let data = job(100);
    let expected = build_packets(&data, 1);
    let mut board = MockBoard::default();
    let options = SendOptions {
        preprocess_crc: false,
        ..SendOptions::default()
    };
    let (result, events) = run(&mut board, &data, options, &|| false);
    assert_eq!(result, Ok(()));
    assert_eq!(
        board.packets,
        expected.iter().map(|p| p.to_vec()).collect::<Vec<_>>()
    );
    assert!(!events.contains(&SendEvent::Ready));
    assert!(events.contains(&SendEvent::Sending(100)));
}
