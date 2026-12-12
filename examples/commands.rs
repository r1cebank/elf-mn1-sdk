//! List the USB command catalog, optionally filtering by hexadecimal item.
use elf_mn1_sdk::commands::COMMANDS;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let item = std::env::args()
        .nth(1)
        .map(|s| u8::from_str_radix(s.trim_start_matches("0x"), 16))
        .transpose()?;
    println!("item/action\toperation\targuments\tsource\tevidence");
    for c in COMMANDS.iter().filter(|c| item.is_none_or(|i| i == c.item)) {
        println!(
            "{:02x}/{:02x}\t{}\t{}\t{:?}\t{:?}",
            c.item, c.action, c.name, c.arguments, c.source, c.evidence
        );
    }
    Ok(())
}
