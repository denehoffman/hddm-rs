use std::{env, error::Error};

mod model {
    include!(env!("HDDM_BENCH_MODEL"));
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().collect();
    let (single, source, destination) = match args.as_slice() {
        [_, source, destination] => (false, source, destination),
        [_, flag, source, destination] if flag == "--single" => (true, source, destination),
        _ => return Err("Usage: worker [--single] INPUT OUTPUT".into()),
    };
    let mut input = model::open(source)?;
    let mut output = model::create(destination)?;
    let mut count = 0_usize;
    if single {
        while let Some(record) = input.read_record::<model::Root>()? {
            output.write_record(&record)?;
            count += 1;
        }
    } else {
        for record in input.records::<model::Root>()? {
            output.write_record(&record?)?;
            count += 1;
        }
    }
    output.finish()?;
    println!("{count}");
    Ok(())
}
