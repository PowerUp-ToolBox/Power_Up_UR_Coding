//! The loopback socket host (#167, DESIGN v2.33): the listener policy's
//! sockets and timers on 127.0.0.1, with `std::net` only. Nothing here is
//! Windows-specific, so the same host runs the end-to-end test on every OS
//! and can serve Linux too.
//!
//! Everything is non-blocking and driven by [`SocketHost::poll`]: accept,
//! read, flush, deadlines and the bind retry. The policy decides; this
//! file only moves bytes and reports.

use std::collections::{BTreeMap, VecDeque};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use powerup_core::platform::{SocketEvent, SocketHost};
use powerup_core::protocol::listener::{BindError, ConnectionId};

struct Connection {
    stream: TcpStream,
    outbox: Vec<u8>,
    /// Close once the outbox is empty.
    closing: bool,
    deadline: Option<Instant>,
}

/// The listener's sockets on 127.0.0.1.
#[derive(Default)]
pub struct LoopbackSockets {
    listener: Option<(u64, TcpListener)>,
    /// Accepted streams waiting for the policy's admit or refuse, oldest
    /// first.
    pending: VecDeque<TcpStream>,
    connections: BTreeMap<ConnectionId, Connection>,
    retry: Option<(u64, Instant)>,
    events: Vec<SocketEvent>,
}

impl LoopbackSockets {
    pub fn new() -> Self {
        Self::default()
    }

    /// The port bound now, for a test that asked for port 0... the policy
    /// never does; a test binds a free port first and passes it.
    pub fn local_port(&self) -> Option<u16> {
        let (_, listener) = self.listener.as_ref()?;
        listener.local_addr().ok().map(|address| address.port())
    }

    fn flush(connection: &mut Connection) -> bool {
        while !connection.outbox.is_empty() {
            match connection.stream.write(&connection.outbox) {
                Ok(0) => return false,
                Ok(written) => {
                    connection.outbox.drain(..written);
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => return true,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => return false,
            }
        }
        true
    }

    fn drop_connection(&mut self, connection: ConnectionId) {
        if let Some(gone) = self.connections.remove(&connection) {
            let _ = gone.stream.shutdown(Shutdown::Both);
            self.events.push(SocketEvent::Closed { connection });
        }
    }
}

impl SocketHost for LoopbackSockets {
    fn listen(&mut self, generation: u64, port: u16) {
        self.listener = None;
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        match TcpListener::bind(address).and_then(|listener| {
            listener.set_nonblocking(true)?;
            Ok(listener)
        }) {
            Ok(listener) => {
                self.listener = Some((generation, listener));
                self.events.push(SocketEvent::Ready { generation });
            }
            Err(error) => {
                let error = if error.kind() == ErrorKind::AddrInUse {
                    BindError::AddressInUse
                } else {
                    BindError::Other(error.to_string())
                };
                self.events.push(SocketEvent::Failed { generation, error });
            }
        }
    }

    fn stop_listening(&mut self) {
        self.listener = None;
        self.retry = None;
        self.pending.clear();
    }

    fn admit(&mut self, connection: ConnectionId) {
        let Some(stream) = self.pending.pop_front() else {
            return;
        };
        if stream.set_nonblocking(true).is_err() {
            self.events.push(SocketEvent::Closed { connection });
            return;
        }
        let _ = stream.set_nodelay(true);
        self.connections.insert(
            connection,
            Connection {
                stream,
                outbox: Vec::new(),
                closing: false,
                deadline: None,
            },
        );
    }

    fn refuse(&mut self) {
        if let Some(stream) = self.pending.pop_front() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn send(&mut self, connection: ConnectionId, bytes: &[u8]) {
        if let Some(open) = self.connections.get_mut(&connection) {
            open.outbox.extend_from_slice(bytes);
            if !Self::flush(open) {
                self.drop_connection(connection);
            }
        }
    }

    fn close(&mut self, connection: ConnectionId) {
        if let Some(open) = self.connections.get_mut(&connection) {
            open.closing = true;
        }
    }

    fn cancel(&mut self, connection: ConnectionId) {
        self.drop_connection(connection);
    }

    fn arm_deadline(&mut self, connection: ConnectionId, seconds: f64) {
        if let Some(open) = self.connections.get_mut(&connection) {
            open.deadline =
                Some(Instant::now() + Duration::from_secs_f64(seconds.clamp(0.0, 86_400.0)));
        }
    }

    fn schedule_retry(&mut self, generation: u64, seconds: f64) {
        self.retry = Some((
            generation,
            Instant::now() + Duration::from_secs_f64(seconds.clamp(0.0, 3_600.0)),
        ));
    }

    fn poll(&mut self) -> Vec<SocketEvent> {
        let now = Instant::now();
        if let Some((generation, due)) = self.retry {
            if due <= now {
                self.retry = None;
                self.events.push(SocketEvent::RetryFired { generation });
            }
        }
        if let Some((generation, listener)) = &self.listener {
            loop {
                match listener.accept() {
                    Ok((stream, peer)) => {
                        // 127.0.0.1 only: the bind already makes it so.
                        if !peer.ip().is_loopback() {
                            continue;
                        }
                        self.pending.push_back(stream);
                        self.events.push(SocketEvent::Accepted {
                            generation: *generation,
                        });
                    }
                    Err(error) if error.kind() == ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
        let ids: Vec<ConnectionId> = self.connections.keys().copied().collect();
        for id in ids {
            let mut gone = false;
            let mut ended = false;
            if let Some(open) = self.connections.get_mut(&id) {
                let mut buffer = [0u8; 16 * 1024];
                loop {
                    match open.stream.read(&mut buffer) {
                        Ok(0) => {
                            ended = true;
                            break;
                        }
                        Ok(read) => self.events.push(SocketEvent::Received {
                            connection: id,
                            bytes: buffer[..read].to_vec(),
                        }),
                        Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                        Err(error) if error.kind() == ErrorKind::Interrupted => {}
                        Err(_) => {
                            gone = true;
                            break;
                        }
                    }
                }
                if !gone && !Self::flush(open) {
                    gone = true;
                }
                if !gone && open.closing && open.outbox.is_empty() {
                    gone = true;
                }
                if !gone && open.deadline.is_some_and(|due| due <= now) {
                    open.deadline = None;
                    self.events
                        .push(SocketEvent::DeadlineFired { connection: id });
                }
            }
            if ended {
                self.events
                    .push(SocketEvent::EndOfStream { connection: id });
            }
            if gone {
                self.drop_connection(id);
            }
        }
        std::mem::take(&mut self.events)
    }
}
