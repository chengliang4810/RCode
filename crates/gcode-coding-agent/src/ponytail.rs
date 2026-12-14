use gcode_context::Ponytail;
use gcode_sessions::{Body, Session};
use std::io::{Error, ErrorKind, Result};

const ENTRY: &str = "gcode.ponytail";

pub fn load(session: &Session) -> Result<Option<Ponytail>> {
    for entry in session.branch().into_iter().rev() {
        if let Body::Custom { custom_type, data } = &entry.body {
            if custom_type == ENTRY {
                return serde_json::from_value(data.clone())
                    .map_err(|_| Error::from(ErrorKind::InvalidData));
            }
        }
    }
    Ok(None)
}

pub fn set(session: &mut Session, mode: Option<Ponytail>) -> Result<()> {
    if load(session)? != mode {
        session.append(Body::Custom {
            custom_type: ENTRY.into(),
            data: serde_json::to_value(mode)?,
        })?;
    }
    Ok(())
}
