//! Offline example. Decode a synthetic reply fragmented across two reads.
use elf_mn1_sdk::protocol::{Decoder, Frame};
fn main() -> std::io::Result<()> {
    let request = Frame::request(0x30, 0, &[0xff])?;
    println!("Tracking status request {request:02x?}");
    let mut decoder = Decoder::default();
    decoder.push(&[0x59, 0x07, 0x01, 0x01]);
    assert!(decoder.next_frame().is_none());
    decoder.push(&[0x30, 0x41, 0x01, 0x00, 0x7b]);
    let reply = decoder.next_frame().expect("valid example reply");
    assert_eq!(reply.payload, [0]);
    println!("Decoded idle camera {reply:?}");
    Ok(())
}
