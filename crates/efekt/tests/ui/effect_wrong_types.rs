use efekt::effect;

#[derive(Debug)]
struct LoadError;

#[effect]
async fn wrong_output(id: u64) -> Result<String, LoadError> {
    Ok(id)
}

#[effect]
async fn wrong_early_error(id: u64) -> Result<u64, LoadError> {
    if id == 0 {
        return Err("zero");
    }
    Ok(id)
}

#[effect]
async fn wrong_conversion(id: &str) -> Result<u64, LoadError> {
    let id = id.parse::<u64>()?;
    Ok(id)
}

#[effect]
async fn not_a_result() -> u64 {
    42
}

fn main() {}
