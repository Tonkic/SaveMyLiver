//! One outstanding overlapped operation per endpoint. No blocking flush:
//! an explicit acknowledgement keeps the connection alive until consumption.
use super::identity::{Process, own};
use anyhow::{Result, ensure};
use std::{
    cell::UnsafeCell,
    io,
    os::windows::io::{AsRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::*,
    System::{IO::*, Pipes::*, Threading::CreateEventW},
};

pub(super) const MAX_REQUEST: usize = 8192;
pub(super) const MAX_REPLY: usize = 16 * 1024 * 1024;

fn name(id: u32) -> Vec<u16> {
    format!(r"\\.\pipe\SaveMyLiver.native.agent.v1.{id}")
        .encode_utf16()
        .chain([0])
        .collect()
}

pub(super) struct Pipe(OwnedHandle);

impl Pipe {
    pub(super) fn listen(child: u32, local: &Process) -> Result<Self> {
        let path = name(child);
        let pipe = local.restricted_pipe(|security| unsafe {
            CreateNamedPipeW(
                path.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                65536,
                MAX_REQUEST as u32,
                0,
                security,
            )
        })?;
        Ok(Self(pipe))
    }

    pub(super) fn open(child: u32) -> Result<Self> {
        // Wait only for admission (the previous client may have just ACKed).
        // Never reopen a connected endpoint or replay a request.
        if unsafe { WaitNamedPipeW(name(child).as_ptr(), 500) } == 0 {
            return Err(io::Error::last_os_error().into());
        }
        Ok(Self(own(unsafe {
            CreateFileW(
                name(child).as_ptr(),
                FILE_READ_DATA | FILE_WRITE_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                0,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
                null_mut(),
            )
        })?))
    }

    pub(super) fn raw(&self) -> HANDLE {
        self.0.as_raw_handle()
    }

    pub(super) fn disconnect(&self) -> Result<()> {
        if unsafe { DisconnectNamedPipe(self.raw()) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_PIPE_NOT_CONNECTED as i32) {
                return Err(error.into());
            }
        }
        Ok(())
    }

    pub(super) fn accept(
        &self,
        live: &dyn Fn() -> Result<()>,
        mut idle: impl FnMut() -> Result<()>,
    ) -> Result<()> {
        live()?;
        let mut op = Pending::new(self.raw())?;
        if unsafe { ConnectNamedPipe(self.raw(), op.io.get()) } == 0 {
            match unsafe { GetLastError() } {
                ERROR_PIPE_CONNECTED => (),
                ERROR_IO_PENDING => {
                    op.active = true;
                    while op.wait(500)?.is_none() {
                        live()?;
                        idle()?;
                    }
                }
                error => return Err(io::Error::from_raw_os_error(error as i32).into()),
            }
        }
        live()
    }

    fn transfer(
        &self,
        deadline: Instant,
        start: impl FnOnce(*mut OVERLAPPED) -> i32,
    ) -> Result<usize> {
        let mut op = Pending::new(self.raw())?;
        ensure!(Instant::now() < deadline, "代理通信超时");
        if start(op.io.get()) == 0 {
            let error = unsafe { GetLastError() };
            if error != ERROR_IO_PENDING {
                return Err(io::Error::from_raw_os_error(error as i32).into());
            }
        }
        op.active = true;
        let remaining = deadline.saturating_duration_since(Instant::now());
        let count = op
            .wait(remaining.as_millis().min(30000) as u32)?
            .unwrap_or(0);
        ensure!(count > 0 && Instant::now() < deadline, "代理通信超时或中断");
        Ok(count as usize)
    }

    fn read_all(&self, mut buf: &mut [u8], deadline: Instant) -> Result<()> {
        while !buf.is_empty() {
            let read = self.transfer(deadline, |op| unsafe {
                ReadFile(
                    self.raw(),
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    null_mut(),
                    op,
                )
            })?;
            buf = &mut buf[read..];
        }
        Ok(())
    }

    pub(super) fn read(&self, limit: usize, deadline: Instant) -> Result<Vec<u8>> {
        let mut header = [0; 4];
        self.read_all(&mut header, deadline)?;
        let len = u32::from_le_bytes(header) as usize;
        ensure!((1..=limit).contains(&len), "无效的代理消息长度");
        let mut bytes = vec![0; len];
        self.read_all(&mut bytes, deadline)?;
        Ok(bytes)
    }

    pub(super) fn write(&self, bytes: &[u8], limit: usize, deadline: Instant) -> Result<()> {
        ensure!((1..=limit).contains(&bytes.len()), "无效的代理消息长度");
        let header = (bytes.len() as u32).to_le_bytes();
        for mut buf in [header.as_slice(), bytes] {
            while !buf.is_empty() {
                let written = self.transfer(deadline, |op| unsafe {
                    WriteFile(self.raw(), buf.as_ptr(), buf.len() as u32, null_mut(), op)
                })?;
                buf = &buf[written..];
            }
        }
        Ok(())
    }
}

// Never move the OVERLAPPED or let a buffer/event go out of scope while the
// kernel still borrows it, including on timeout, revocation and unwinding.
struct Pending {
    pipe: HANDLE,
    _event: OwnedHandle,
    io: Box<UnsafeCell<OVERLAPPED>>,
    active: bool,
}

impl Pending {
    fn new(pipe: HANDLE) -> Result<Self> {
        let event = own(unsafe { CreateEventW(null(), 1, 0, null()) })?;
        Ok(Self {
            pipe,
            io: Box::new(UnsafeCell::new(OVERLAPPED {
                hEvent: event.as_raw_handle(),
                ..Default::default()
            })),
            _event: event,
            active: false,
        })
    }

    fn wait(&mut self, millis: u32) -> Result<Option<u32>> {
        let mut count = 0;
        if unsafe { GetOverlappedResultEx(self.pipe, self.io.get(), &mut count, millis, 0) } == 0 {
            let error = unsafe { GetLastError() };
            if error == WAIT_TIMEOUT {
                return Ok(None);
            }
            return Err(io::Error::from_raw_os_error(error as i32).into());
        }
        self.active = false;
        Ok(Some(count))
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if self.active {
            unsafe {
                CancelIoEx(self.pipe, self.io.get());
                // Cancellation can race completion. Drain only this local I/O.
                GetOverlappedResult(self.pipe, self.io.get(), &mut 0, 1);
            }
        }
    }
}
