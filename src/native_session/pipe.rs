//! One local, inbound-only pipe per request. The child never reads commands.
use super::inventory::MAX_BYTES;
use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsString,
    io,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::PathBuf,
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{EqualSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser},
    Storage::FileSystem::*,
    System::{Pipes::*, RemoteDesktop::ProcessIdToSessionId, Threading::*},
};

fn ok(value: i32) -> io::Result<()> {
    if value == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn handle(raw: HANDLE) -> io::Result<OwnedHandle> {
    if raw.is_null() || raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // All callers transfer newly opened process, token or pipe handles.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

pub(super) fn session(pid: u32) -> Result<u32> {
    let mut id = 0;
    unsafe {
        ok(ProcessIdToSessionId(pid, &mut id))?;
    }
    Ok(id)
}

pub(super) fn process(pid: u32) -> Result<OwnedHandle> {
    Ok(handle(unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)
    })?)
}

pub(super) fn path(process: &OwnedHandle) -> Result<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    unsafe {
        ok(QueryFullProcessImageNameW(
            process.as_raw_handle(),
            0,
            buf.as_mut_ptr(),
            &mut len,
        ))?;
    }
    Ok(PathBuf::from(OsString::from_wide(&buf[..len as usize])))
}

// TOKEN_USER contains a pointer into the caller-provided, aligned buffer.
fn user(process: HANDLE, data: &mut [usize; 32]) -> Result<()> {
    let mut raw = null_mut();
    let mut bytes = 0;
    unsafe {
        ok(OpenProcessToken(process, TOKEN_QUERY, &mut raw))?;
        let token = handle(raw)?;
        ok(GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            data.as_mut_ptr().cast(),
            std::mem::size_of_val(data) as u32,
            &mut bytes,
        ))?;
    }
    ensure!(
        bytes as usize >= size_of::<TOKEN_USER>(),
        "missing user information"
    );
    Ok(())
}

fn peer(pipe: &OwnedHandle, expected: u32, client: bool) -> Result<OwnedHandle> {
    let mut pid = 0;
    let mut sid = 0;
    let raw = pipe.as_raw_handle();
    unsafe {
        if client {
            ok(GetNamedPipeClientProcessId(raw, &mut pid))?;
            ok(GetNamedPipeClientSessionId(raw, &mut sid))?;
        } else {
            ok(GetNamedPipeServerProcessId(raw, &mut pid))?;
            ok(GetNamedPipeServerSessionId(raw, &mut sid))?;
        }
    }
    ensure!(sid == expected && pid != 0, "unexpected pipe session");
    let other = process(pid)?;
    ensure!(
        session(pid)? == expected && path(&other)? == std::env::current_exe()?,
        "unexpected agent process"
    );
    let mut local = [0usize; 32];
    let mut remote = [0usize; 32];
    // Both TOKEN_USER buffers stay in place until EqualSid returns.
    unsafe {
        user(GetCurrentProcess(), &mut local)?;
        user(other.as_raw_handle(), &mut remote)?;
        ensure!(
            EqualSid(
                (*local.as_ptr().cast::<TOKEN_USER>()).User.Sid,
                (*remote.as_ptr().cast::<TOKEN_USER>()).User.Sid
            ) != 0,
            "unexpected agent account"
        );
    }
    Ok(other)
}

fn name(id: u32) -> Vec<u16> {
    format!(r"\\.\pipe\SaveMyLiver.windows.v1.{id}")
        .encode_utf16()
        .chain([0])
        .collect()
}

fn listen(endpoint: &[u16]) -> Result<OwnedHandle> {
    let pipe = unsafe {
        CreateNamedPipeW(
            endpoint.as_ptr(),
            PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            0,
            MAX_BYTES as u32,
            0,
            null(),
        )
    };
    Ok(handle(pipe)?)
}

pub(super) fn receive(id: u32) -> Result<Vec<u8>> {
    let pipe = listen(&name(id)).context("原生分身查询已在使用或不可用")?;
    read(pipe, id, Duration::from_secs(3))
}

fn read(pipe: OwnedHandle, id: u32, timeout: Duration) -> Result<Vec<u8>> {
    let start = Instant::now();
    let raw = pipe.as_raw_handle();
    loop {
        ensure!(
            start.elapsed() < timeout,
            "未连接只读代理，请在原生分身内启动 native-window-agent"
        );
        if unsafe { ConnectNamedPipe(raw, null_mut()) } != 0 {
            break;
        }
        match unsafe { GetLastError() } {
            ERROR_PIPE_CONNECTED => break,
            ERROR_PIPE_LISTENING => thread::sleep(Duration::from_millis(20)),
            _ => anyhow::bail!("原生分身代理连接失败"),
        }
    }
    let _agent = peer(&pipe, id, true)?;
    let mut buf = vec![0u8; MAX_BYTES];
    loop {
        ensure!(start.elapsed() < timeout, "原生分身代理响应超时");
        let mut count = 0;
        if unsafe {
            ReadFile(
                raw,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut count,
                null_mut(),
            )
        } != 0
        {
            ensure!(
                count > 0 && start.elapsed() < timeout,
                "empty or late window inventory"
            );
            buf.truncate(count as usize);
            return Ok(buf);
        }
        ensure!(
            unsafe { GetLastError() } == ERROR_NO_DATA,
            "无法读取原生分身清单"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn offer(
    id: u32,
    console: u32,
    collect: impl FnOnce() -> Result<Vec<u8>>,
) -> Result<bool> {
    send(&name(id), console, collect)
}

fn send(endpoint: &[u16], console: u32, collect: impl FnOnce() -> Result<Vec<u8>>) -> Result<bool> {
    let pipe = handle(unsafe {
        CreateFileW(
            endpoint.as_ptr(),
            FILE_WRITE_DATA | SYNCHRONIZE,
            0,
            null(),
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
            null_mut(),
        )
    });
    let pipe = match pipe {
        Ok(pipe) => pipe,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let _host = peer(&pipe, console, false)?;
    let bytes = collect()?;
    ensure!(
        !bytes.is_empty() && bytes.len() <= MAX_BYTES,
        "window inventory too large"
    );
    let mut count = 0;
    unsafe {
        ok(WriteFile(
            pipe.as_raw_handle(),
            bytes.as_ptr(),
            bytes.len() as u32,
            &mut count,
            null_mut(),
        ))?;
    }
    // Keep the peer alive until the authenticated reader consumes the message
    // or closes its three-second request. No additional request is accepted.
    unsafe {
        ok(FlushFileBuffers(pipe.as_raw_handle()))?;
    }
    ensure!(count as usize == bytes.len(), "incomplete inventory");
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_message_and_peer_identity_without_window_access() -> Result<()> {
        let id = session(std::process::id())?;
        let endpoint: Vec<u16> = format!(r"\\.\pipe\SaveMyLiver.offline.{}", uuid::Uuid::new_v4())
            .encode_utf16()
            .chain([0])
            .collect();
        let listener = listen(&endpoint)?;
        let reader = thread::spawn(move || read(listener, id, Duration::from_secs(3)));
        assert!(send(&endpoint, id, || Ok(b"test".to_vec()))?);
        assert_eq!(reader.join().unwrap()?, b"test");
        let listener = listen(&endpoint)?;
        assert!(send(&endpoint, id.wrapping_add(1), || panic!("unverified peer")).is_err());
        drop(listener);
        assert!(read(listen(&endpoint)?, id, Duration::ZERO).is_err());
        Ok(())
    }
}
