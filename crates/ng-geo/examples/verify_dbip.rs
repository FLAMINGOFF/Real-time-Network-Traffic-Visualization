use maxminddb::Reader;
use std::{
    env,
    error::Error,
    net::IpAddr,
    time::{SystemTime, UNIX_EPOCH},
};

fn main() -> Result<(), Box<dyn Error>> {
    let path = env::args_os().nth(1).ok_or("expected database path")?;
    let reader = Reader::open_readfile(path)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let epoch = reader.metadata.build_epoch;
    if !reader
        .metadata
        .database_type
        .to_lowercase()
        .contains("country")
        || epoch > now + 86400
        || now.saturating_sub(epoch) > 45 * 86400
    {
        return Err("invalid DB-IP country database edition or age".into());
    }
    for sample in ["1.1.1.1", "8.8.8.8", "2001:4860:4860::8888"] {
        let record: maxminddb::geoip2::Country<'_> = reader.lookup(sample.parse::<IpAddr>()?)?;
        if record
            .country
            .and_then(|country| country.iso_code)
            .is_none()
        {
            return Err("sample has no country".into());
        }
    }
    Ok(())
}
