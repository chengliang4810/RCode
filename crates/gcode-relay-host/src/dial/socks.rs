use std::{
    io::{self, Error, ErrorKind},
    net::IpAddr,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, lookup_host},
};
use url::{Host, Url};

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidData, "invalid SOCKS5 response")
}

fn denied() -> Error {
    Error::new(
        ErrorKind::PermissionDenied,
        "SOCKS5 authentication rejected",
    )
}

fn append_field(bytes: &mut Vec<u8>, field: &str) -> io::Result<()> {
    if !(1..=255).contains(&field.len()) {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "invalid SOCKS5 field length",
        ));
    }
    bytes.push(field.len() as u8);
    bytes.extend_from_slice(field.as_bytes());
    Ok(())
}

async fn request(target: &Url, remote_dns: bool) -> io::Result<Vec<u8>> {
    let port = target
        .port_or_known_default()
        .ok_or(ErrorKind::InvalidInput)?;
    let mut bytes = vec![5, 1, 0];
    let address = match target.host().ok_or(ErrorKind::InvalidInput)? {
        Host::Domain(name) if remote_dns => {
            bytes.push(3);
            append_field(&mut bytes, name)?;
            None
        }
        Host::Domain(name) => Some(
            lookup_host((name, port))
                .await?
                .next()
                .ok_or(ErrorKind::AddrNotAvailable)?
                .ip(),
        ),
        Host::Ipv4(ip) => Some(IpAddr::V4(ip)),
        Host::Ipv6(ip) => Some(IpAddr::V6(ip)),
    };
    match address {
        Some(IpAddr::V4(ip)) => {
            bytes.push(1);
            bytes.extend_from_slice(&ip.octets());
        }
        Some(IpAddr::V6(ip)) => {
            bytes.push(4);
            bytes.extend_from_slice(&ip.octets());
        }
        None => {}
    }
    bytes.extend_from_slice(&port.to_be_bytes());
    Ok(bytes)
}

pub(super) async fn connect(stream: &mut TcpStream, proxy: &Url, target: &Url) -> io::Result<()> {
    let credentials = super::credentials(proxy)?;
    let method = if credentials.is_some() { 2 } else { 0 };
    let command = request(target, proxy.scheme() == "socks5h").await?;
    stream.write_all(&[5, 1, method]).await?;
    let mut choice = [0; 2];
    stream.read_exact(&mut choice).await?;
    if choice[0] != 5 {
        return Err(invalid());
    }
    if choice[1] != method {
        return Err(denied());
    }
    if let Some((user, password)) = credentials {
        let mut auth = vec![1];
        append_field(&mut auth, &user)?;
        append_field(&mut auth, &password)?;
        stream.write_all(&auth).await?;
        stream.read_exact(&mut choice).await?;
        if choice != [1, 0] {
            return Err(denied());
        }
    }
    stream.write_all(&command).await?;
    let mut head = [0; 4];
    stream.read_exact(&mut head).await?;
    if head[0] != 5 || head[2] != 0 {
        return Err(invalid());
    }
    if head[1] != 0 {
        return Err(Error::new(
            ErrorKind::ConnectionRefused,
            "SOCKS5 connection rejected",
        ));
    }
    let length = match head[3] {
        1 => 4,
        4 => 16,
        3 => match stream.read_u8().await? {
            0 => return Err(invalid()),
            n => n as usize,
        },
        _ => return Err(invalid()),
    };
    let mut bound = [0; 257];
    stream.read_exact(&mut bound[..length + 2]).await?;
    Ok(())
}
