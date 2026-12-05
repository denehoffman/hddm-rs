use std::{env, error::Error};

mod model {
    include!(env!("HDDM_BENCH_MODEL"));
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().collect();
    let [_, source, destination] = args.as_slice() else {
        return Err("Usage: worker INPUT OUTPUT".into());
    };
    let mut input = model::open(source)?;
    let mut output = model::create(destination)?;
    let mut count = 0_usize;
    for record in input.records::<model::Root>()? {
        output.write_record(&record?)?;
        count += 1;
    }
    output.finish()?;
    println!("{count}");
    Ok(())
}
