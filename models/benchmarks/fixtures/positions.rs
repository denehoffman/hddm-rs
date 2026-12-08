use std::{env, error::Error, path::Path};

use hddm::RecordPosition;

mod model {
    include!(env!("HDDM_BENCH_MODEL"));
}

fn event_number(record: model::Root) -> Result<i32, Box<dyn Error>> {
    Ok(record
        .physics_event
        .ok_or("missing physics event")?
        .event_no)
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let [mode, source, positions @ ..] = arguments.as_slice() else {
        return Err("Usage: worker index INPUT | seek INPUT [START OFFSET STATUS]...".into());
    };
    let mut input = model::open(Path::new(source))?;
    match mode.to_str() {
        Some("index") if positions.is_empty() => {
            while let Some(record) = input.read_record::<model::Root>()? {
                let position = input.record_position()?.ok_or("record has no position")?;
                println!(
                    "{} {} {} {}",
                    event_number(record)?,
                    position.block_start,
                    position.block_offset,
                    position.block_status,
                );
            }
        }
        Some("seek") if positions.len() % 3 == 0 => {
            for fields in positions.chunks_exact(3) {
                let field =
                    |index: usize| fields[index].to_str().ok_or("expected a position field");
                let position = RecordPosition {
                    block_start: field(0)?.parse()?,
                    block_offset: field(1)?.parse()?,
                    block_status: field(2)?.parse()?,
                };
                input.seek_to_record(position)?;
                let record = input
                    .read_record::<model::Root>()?
                    .ok_or("position did not identify a record")?;
                if input.record_position()? != Some(position) {
                    return Err("record was read at a different position".into());
                }
                println!("{}", event_number(record)?);
            }
        }
        _ => return Err("Usage: worker index INPUT | seek INPUT [START OFFSET STATUS]...".into()),
    }
    Ok(())
}
