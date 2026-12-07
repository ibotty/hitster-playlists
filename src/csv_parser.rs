use csv::{Reader, Writer};
use log::{error, info, warn};
use serde::{Serialize, de::DeserializeOwned};
use std::error::Error;

pub fn read_csv<Type>(filename: &str) -> Result<Vec<Type>, Box<dyn Error>>
where
    Type: DeserializeOwned,
{
    let mut rdr = match Reader::from_path(filename) {
        Ok(r) => r,
        Err(e) => {
            error!("Could not open file '{}': {}", filename, e);
            return Err(Box::new(e));
        }
    };
    let mut list = Vec::new();

    for result in rdr.deserialize() {
        match result {
            Ok(record) => list.push(record),
            Err(e) => {
                warn!("Skipping invalid row in {}: {}", filename, e);
            }
        }
    }
    Ok(list)
}

pub fn write_csv<Type>(filename: &str, data: &[Type]) -> Result<(), Box<dyn Error>>
where
    Type: Serialize,
{
    let mut wtr = match Writer::from_path(filename) {
        Ok(w) => w,
        Err(e) => {
            error!("Could not create file '{}': {}", filename, e);
            return Err(Box::new(e));
        }
    };

    for record in data {
        if let Err(e) = wtr.serialize(record) {
            error!("Error serializing record in {}: {}", filename, e);
            return Err(Box::new(e));
        }
    }

    wtr.flush()?;

    info!("Successfully wrote {} records to {}", data.len(), filename);
    Ok(())
}
