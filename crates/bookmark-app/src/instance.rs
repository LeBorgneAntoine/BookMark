//! Only one copy of the application runs at a time, since two would overwrite each other's
//! books. A second one asks the first to come forward and leaves.

use std::{
    fs::{File, OpenOptions},
    io::{Read as _, Seek as _, Write as _},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
};

/// Held for as long as the application runs.
pub struct Instance {
    _lock: File,
    listener: Option<TcpListener>,
}

impl Instance {
    /// Returns `None` when another copy is running. It has been told to show itself.
    pub fn claim(folder: &Path) -> std::io::Result<Option<Self>> {
        std::fs::create_dir_all(folder)?;
        let open = |name: &str| {
            OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(folder.join(name))
        };
        let lock = open("instance.lock")?;
        // A separate file, because Windows does not let others read a locked one.
        let mut port = open("instance.port")?;
        if lock.try_lock().is_err() {
            let mut text = String::new();
            port.read_to_string(&mut text)?;
            if let Ok(port) = text.trim().parse::<u16>() {
                let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, port));
            }
            return Ok(None);
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok();
        if let Some(address) = listener.as_ref().and_then(|l| l.local_addr().ok()) {
            port.set_len(0)?;
            port.rewind()?;
            write!(port, "{}", address.port())?;
        }
        Ok(Some(Self { _lock: lock, listener }))
    }

    /// Calls `wake` whenever another copy was started. Nothing is read from connections.
    pub fn on_wake(&mut self, wake: impl Fn() + Send + 'static) {
        if let Some(listener) = self.listener.take() {
            std::thread::spawn(move || {
                for connection in listener.incoming() {
                    if connection.is_ok() {
                        wake();
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_copy_wakes_the_first() {
        let folder = tempfile::tempdir().unwrap();
        let mut first = Instance::claim(folder.path()).unwrap().unwrap();
        let (sender, woken) = std::sync::mpsc::channel();
        first.on_wake(move || sender.send(()).unwrap());
        assert!(Instance::claim(folder.path()).unwrap().is_none());
        woken.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn the_place_is_free_again_afterwards() {
        let folder = tempfile::tempdir().unwrap();
        drop(Instance::claim(folder.path()).unwrap().unwrap());
        assert!(Instance::claim(folder.path()).unwrap().is_some());
    }
}
