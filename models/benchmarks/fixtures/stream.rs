use std::{
    env,
    error::Error,
    fs::File,
    io::{BufReader, BufWriter},
};

use hddm::{Compression, Integrity};

mod model {
    include!(env!("HDDM_BENCH_MODEL"));
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().collect();
    let (append, skip, files) = match args.as_slice() {
        [_, flag, files @ ..] if flag == "--append" => (true, 0, files),
        [_, flag, count, files @ ..] if flag == "--skip" => (
            false,
            count
                .to_str()
                .ok_or("expected a skip count")?
                .parse::<usize>()?,
            files,
        ),
        [_, files @ ..] => (false, 0, files),
        [] => unreachable!(),
    };
    let [source, destination, changes @ ..] = files else {
        return Err(
            "Usage: worker [--append | --skip COUNT] INPUT OUTPUT [RECORD FLAGS]...".into(),
        );
    };
    if changes.len() % 2 != 0 {
        return Err("Each record index needs stream flags".into());
    }
    let schedule: Vec<_> = changes
        .chunks_exact(2)
        .map(|change| {
            let record = change[0]
                .to_str()
                .ok_or("expected a record index")?
                .parse::<usize>()?;
            let flags = change[1]
                .to_str()
                .ok_or("expected stream flags")?
                .parse::<u32>()?;
            Ok::<_, Box<dyn Error>>((record, flags))
        })
        .collect::<Result<_, _>>()?;
    let mut schedule = schedule.into_iter().peekable();
    let mut input = if skip == 0 {
        model::from_reader(File::open(source)?)?
    } else {
        model::from_bufread(BufReader::with_capacity(31, File::open(source)?))?
    };
    if input.skip_records(skip)? != skip {
        return Err("Unexpected EOF while skipping records".into());
    }
    let mut output = if append {
        model::append(destination)?
    } else {
        model::from_writer(BufWriter::new(File::create(destination)?))?
    };
    let mut count = 0;
    for record in input.records::<model::Root>()? {
        if let Some(&(index, flags)) = schedule.peek()
            && index == count
        {
            output.set_compression(match flags & 0xf0 {
                0 => Compression::None,
                0x10 => Compression::Zlib,
                0x20 => Compression::Bzip2,
                _ => return Err("unsupported fixture compression".into()),
            })?;
            output.set_integrity(match flags & 0x0f {
                0 => Integrity::None,
                1 => Integrity::Crc32,
                _ => return Err("unsupported fixture integrity mode".into()),
            })?;
            schedule.next();
        }
        output.write_record(&record?)?;
        count += 1;
    }
    if schedule.next().is_some() {
        return Err("Stream flag schedule extends beyond available records".into());
    }
    output.finish()?;
    println!("{count}");
    Ok(())
}
