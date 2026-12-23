//! Parity tests of the USB packet builder against `nano_library.py`.

use std::fs;

use k40_usb::{
    ESTOP, HELLO, HOME, UNLOCK, build_packets, one_wire_crc,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    constants: Constants,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Constants {
    hello: Vec<u8>,
    unlock: Vec<u8>,
    home: Vec<u8>,
    estop: Vec<u8>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    passes: u32,
    data: Vec<u8>,
    packets: Vec<Vec<u8>>,
}

#[test]
fn packets_and_commands_match_python_reference() {
    let text = fs::read_to_string("tests/fixtures/usb_cases.json").unwrap();
    let fixture: Fixture = serde_json::from_str(&text).unwrap();
    assert_eq!(HELLO, fixture.constants.hello.as_slice());
    assert_eq!(UNLOCK, fixture.constants.unlock.as_slice());
    assert_eq!(HOME, fixture.constants.home.as_slice());
    assert_eq!(ESTOP, fixture.constants.estop.as_slice());
    for case in &fixture.cases {
        let packets = build_packets(&case.data, case.passes);
        let got: Vec<Vec<u8>> = packets.iter().map(|p| p.to_vec()).collect();
        assert_eq!(got, case.packets, "case {}", case.name);
        for packet in &packets {
            assert_eq!(packet.len(), 34, "case {}", case.name);
            assert_eq!(
                packet[33],
                one_wire_crc(&packet[1..32]),
                "case {} CRC",
                case.name
            );
        }
    }
}
