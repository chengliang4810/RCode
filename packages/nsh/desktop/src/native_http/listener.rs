use crate::{os::write_atomic_private, pairing::Pairing};
use std::{fs, io, net::Ipv4Addr, path::Path, time::Duration};
use tokio::{
    net::{TcpListener, TcpSocket, TcpStream},
    time::timeout,
};

fn socket() -> io::Result<TcpSocket> {
    let socket = TcpSocket::new_v4()?;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawSocket;
        use windows_sys::Win32::Networking::WinSock::{
            SO_EXCLUSIVEADDRUSE, SOCKET_ERROR, SOL_SOCKET, WSAGetLastError, setsockopt,
        };
        let enabled = 1i32.to_ne_bytes();
        // The borrowed handle and the BOOL buffer remain alive for the synchronous call.
        unsafe {
            if setsockopt(
                socket.as_raw_socket() as _,
                SOL_SOCKET,
                SO_EXCLUSIVEADDRUSE,
                enabled.as_ptr(),
                enabled.len() as i32,
            ) == SOCKET_ERROR
            {
                return Err(io::Error::from_raw_os_error(WSAGetLastError()));
            }
        }
    }
    #[cfg(unix)]
    socket.set_reuseaddr(true)?;
    Ok(socket)
}

fn occupied(error: &io::Error) -> bool {
    #[cfg(windows)]
    if error.raw_os_error() == Some(windows_sys::Win32::Networking::WinSock::WSAEACCES) {
        return true;
    }
    error.kind() == io::ErrorKind::AddrInUse
}

async fn owns_loopback(listener: &TcpListener) -> io::Result<bool> {
    let target = (Ipv4Addr::LOCALHOST, listener.local_addr()?.port());
    let probe = timeout(Duration::from_secs(2), TcpStream::connect(target)).await??;
    let local = probe.local_addr()?;
    let remote = probe.peer_addr()?;
    // A wildcard listener can coexist with a more specific binding on Windows.
    let accepted = timeout(Duration::from_secs(2), async {
        loop {
            let (stream, peer) = listener.accept().await?;
            if peer == local && stream.local_addr()? == remote {
                return Ok::<_, io::Error>(stream);
            }
        }
    })
    .await;
    drop(probe);
    match accepted {
        Ok(result) => result.map(|_| true),
        Err(_) => Ok(false),
    }
}

async fn listen(preferred: u16) -> io::Result<TcpListener> {
    let mut port = preferred;
    loop {
        let socket = socket()?;
        let address = (Ipv4Addr::UNSPECIFIED, port).into();
        match socket.bind(address).and_then(|()| socket.listen(1024)) {
            Ok(listener) => {
                if owns_loopback(&listener).await? {
                    return Ok(listener);
                }
                if port == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        "loopback occupied",
                    ));
                }
            }
            Err(error) if port != 0 && occupied(&error) => {}
            Err(error) => return Err(error),
        }
        port = 0;
    }
}

pub(super) async fn open(data: &Path) -> io::Result<(TcpListener, Pairing)> {
    let path = data.join("native-port");
    let preferred = match fs::read_to_string(&path) {
        Ok(value) => value
            .parse::<u16>()
            .ok()
            .filter(|p| *p >= 1024)
            .unwrap_or(0),
        Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
        Err(error) => return Err(error),
    };
    let listener = listen(preferred).await?;
    let port = listener.local_addr()?.port();
    let pairing = Pairing::open(data)?;
    if port != preferred {
        write_atomic_private(&path, port.to_string().as_bytes()).map_err(io::Error::other)?;
    }
    Ok((listener, pairing))
}

#[cfg(test)]
mod tests;
