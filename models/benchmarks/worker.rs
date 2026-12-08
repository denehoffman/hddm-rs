use std::{env, error::Error};

mod model {
    include!(env!("HDDM_BENCH_MODEL"));
}

const SLABS: usize = 4;
const SIDES: usize = 2;
const HITS: usize = 4;
const RUN_NUMBER: i32 = 90001;

fn write_records(path: &str, count: i32, status: u8) -> Result<(), Box<dyn Error>> {
    let compression = match status & !1 {
        0 => hddm::Compression::None,
        0x10 => hddm::Compression::Zlib,
        0x20 => hddm::Compression::Bzip2,
        _ => return Err("unsupported benchmark stream status".into()),
    };
    let mut output = model::create(path)?;
    output.set_compression(compression)?;
    if status & 1 != 0 {
        output.set_integrity(hddm::Integrity::Crc32)?;
    }
    for id in 0..count {
        let slabs = (0..SLABS)
            .map(|slab| model::Slab {
                y: slab as f32 * 0.5,
                side: Some(
                    (0..SIDES)
                        .map(|side| model::Side {
                            end: side as i32,
                            hit: Some(
                                (0..HITS)
                                    .map(|hit| {
                                        let tick =
                                            id % 1024 + ((slab * SIDES + side) * HITS + hit) as i32;
                                        model::Hit {
                                            d_e: (tick + 1) as f32 * 0.125,
                                            t: tick as f32 * 0.25,
                                        }
                                    })
                                    .collect(),
                            ),
                        })
                        .collect(),
                ),
            })
            .collect();
        let record = model::Hddm {
            physics_event: Some(model::PhysicsEvent {
                event_no: id,
                run_no: RUN_NUMBER,
                forward_tof: Some(model::ForwardTof { slab: Some(slabs) }),
            }),
        };
        output.write_record(&record)?;
    }
    Ok(output.finish()?)
}

fn write_sparse_records(path: &str) -> Result<(), hddm::HddmError> {
    let mut output = model::create(path)?.with_compression(hddm::Compression::None)?;
    let forward_tof = [
        None,
        Some(model::ForwardTof { slab: Some(vec![]) }),
        Some(model::ForwardTof {
            slab: Some(vec![model::Slab {
                y: 1.25,
                side: None,
            }]),
        }),
    ];
    for (id, forward_tof) in forward_tof.into_iter().enumerate() {
        output.set_compression(hddm::Compression::None)?;
        output.write_record(&model::Hddm {
            physics_event: Some(model::PhysicsEvent {
                event_no: id as i32,
                run_no: RUN_NUMBER,
                forward_tof,
            }),
        })?;
    }
    output.finish()
}

fn read_records(path: &str) -> Result<(), Box<dyn Error>> {
    let mut input = model::open(path)?;
    let (mut count, mut checksum) = (0_u64, 0_u64);
    for record in input.records::<model::Hddm>()? {
        let record = record?;
        let event = record.physics_event.ok_or("missing physicsEvent")?;
        let tof = event.forward_tof.ok_or("missing forwardTOF")?;
        let slabs = tof.slab.ok_or("missing slabs")?;
        let sides = slabs[SLABS - 1].side.as_ref().ok_or("missing sides")?;
        let hits = sides[SIDES - 1].hit.as_ref().ok_or("missing hits")?;
        let last_time = hits[HITS - 1].t;
        checksum += event.event_no as u64 + event.run_no as u64 + (last_time * 4.0) as u64;
        count += 1;
    }
    println!("{count} {checksum}");
    Ok(())
}

fn copy_records(source: &str, destination: &str) -> Result<(), Box<dyn Error>> {
    let mut input = model::open(source)?;
    let mut output = model::create(destination)?;
    let mut count = 0;
    for record in input.records::<model::Hddm>()? {
        output.write_record(&record?)?;
        count += 1;
    }
    output.finish()?;
    println!("{count}");
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().collect();
    match args.as_slice() {
        [_, mode, path] if mode == "read" => read_records(path)?,
        [_, mode, path] if mode == "write-empty" => {
            write_records(path, 0, 0)?;
            return Ok(());
        }
        [_, mode, path] if mode == "write-sparse" => {
            write_sparse_records(path)?;
            return Ok(());
        }
        [_, mode, source, destination] if mode == "copy" => {
            return copy_records(source, destination);
        }
        [_, mode, path, count, status @ ..] if mode == "write" && status.len() <= 1 => {
            let count = count.parse::<i32>()?;
            if count < 1 {
                return Err("RECORDS must be positive".into());
            }
            let status = status
                .first()
                .map(|flags| flags.parse::<u8>())
                .transpose()?
                .unwrap_or(0);
            write_records(path, count, status)?;
        }
        _ => {
            return Err(concat!(
                "Usage: worker read FILE | write FILE RECORDS [STATUS] | write-empty FILE | ",
                "write-sparse FILE | copy INPUT OUTPUT"
            )
            .into());
        }
    }
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status")?;
        let peak = status
            .lines()
            .find_map(|line| line.strip_prefix("VmHWM:"))
            .and_then(|value| value.split_whitespace().next())
            .ok_or("missing VmHWM in /proc/self/status")?;
        println!("rss {}", peak.parse::<u64>()?);
    }
    Ok(())
}
