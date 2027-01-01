//! Pin both primary tokens, executable paths and live process handles. The
//! pipe name and a PID reported in an application message are not evidence.
use anyhow::{Result, ensure};
use std::{
    io,
    mem::size_of_val,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT},
    Security::*,
    System::{Pipes::*, RemoteDesktop::*, Threading::*},
};

pub(super) fn ok(value: i32) -> io::Result<()> {
    if value == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub(super) fn own(raw: HANDLE) -> io::Result<OwnedHandle> {
    if raw.is_null() || raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // Called only for newly acquired, CloseHandle-compatible handles.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

#[derive(PartialEq)]
struct Identity {
    image: Vec<u16>,
    // SID bytes, padded with zeroes; DWORD alignment also needed by ACL APIs.
    sid: [u32; SECURITY_MAX_SID_SIZE as usize / 4],
    token_id: (u32, i32),
    logon: (u32, i32),
    elevated: u32,
}

fn info<T>(token: &OwnedHandle, kind: TOKEN_INFORMATION_CLASS, value: &mut T) -> Result<usize> {
    let mut len = 0;
    unsafe {
        ok(GetTokenInformation(
            token.as_raw_handle(),
            kind,
            std::ptr::from_mut(value).cast(),
            size_of::<T>() as u32,
            &mut len,
        ))?;
    }
    ensure!(len as usize <= size_of::<T>(), "无效的令牌信息");
    Ok(len as usize)
}

fn inspect(process: &OwnedHandle, pid: u32, expected: u32) -> Result<Identity> {
    let handle = process.as_raw_handle();
    let mut session = 0;
    let mut image = vec![0; 32768];
    let mut chars = image.len() as u32;
    let mut raw = null_mut();
    unsafe {
        ok(ProcessIdToSessionId(pid, &mut session))?;
        ensure!(
            session == expected && GetProcessId(handle) == pid,
            "代理进程会话不匹配"
        );
        ok(QueryFullProcessImageNameW(
            handle,
            0,
            image.as_mut_ptr(),
            &mut chars,
        ))?;
        ok(OpenProcessToken(handle, TOKEN_QUERY, &mut raw))?;
    }
    let token = own(raw)?;
    ensure!(
        (1..image.len()).contains(&(chars as usize)),
        "无法确认代理程序"
    );
    image.truncate(chars as usize);
    let mut stats = TOKEN_STATISTICS::default();
    let mut elevated = TOKEN_ELEVATION::default();
    ensure!(
        info(&token, TokenSessionId, &mut session)? == size_of::<u32>()
            && session == expected
            && info(&token, TokenStatistics, &mut stats)? == size_of::<TOKEN_STATISTICS>()
            && stats.TokenType == TokenPrimary
            && info(&token, TokenElevation, &mut elevated)? == size_of::<TOKEN_ELEVATION>(),
        "无法确认代理令牌"
    );
    let mut buffer = [0usize; 32];
    ensure!(
        info(&token, TokenUser, &mut buffer)? >= size_of::<TOKEN_USER>(),
        "无法核对代理账户"
    );
    let mut sid = [0u32; SECURITY_MAX_SID_SIZE as usize / 4];
    // The SID is embedded in the aligned GetTokenInformation buffer. Keep
    // that buffer in place until the validated SID has been copied out.
    unsafe {
        let user = (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        ensure!(!user.is_null() && IsValidSid(user) != 0, "无效的代理账户");
        ok(CopySid(
            SECURITY_MAX_SID_SIZE,
            sid.as_mut_ptr().cast(),
            user,
        ))?;
        ensure!(
            WaitForSingleObject(handle, 0) == WAIT_TIMEOUT,
            "代理进程已退出"
        );
    }
    Ok(Identity {
        image,
        sid,
        token_id: (stats.TokenId.LowPart, stats.TokenId.HighPart),
        logon: (
            stats.AuthenticationId.LowPart,
            stats.AuthenticationId.HighPart,
        ),
        elevated: elevated.TokenIsElevated,
    })
}

pub(super) struct Process {
    handle: OwnedHandle,
    pid: u32,
    session: u32,
    identity: Identity,
}

impl Process {
    fn pin(pid: u32, session: u32) -> Result<Self> {
        ensure!(pid != 0, "无效的代理进程");
        let handle = own(unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        })?;
        let identity = inspect(&handle, pid, session)?;
        Ok(Self {
            handle,
            pid,
            session,
            identity,
        })
    }

    pub(super) fn local(session: u32) -> Result<Self> {
        Self::pin(std::process::id(), session)
    }

    pub(super) fn verify(&self, console: u32) -> Result<()> {
        ensure!(
            unsafe { WTSGetActiveConsoleSessionId() } == console,
            "主桌面已变化"
        );
        ensure!(
            inspect(&self.handle, self.pid, self.session)? == self.identity,
            "代理身份已变化"
        );
        Ok(())
    }

    pub(super) fn peer(&self, pipe: HANDLE, session: u32, server: bool) -> Result<Self> {
        let (pid, found) = endpoint(pipe, server)?;
        ensure!(found == session, "代理端点会话不匹配");
        let peer = Self::pin(pid, session)?;
        // The child is always the pipe server; the WTS console is always the
        // client. Both ends verify the same roles, never an arbitrary pair.
        let (controller, child) = if server { (&peer, self) } else { (self, &peer) };
        ensure!(
            self.identity.image == peer.identity.image && self.identity.sid == peer.identity.sid,
            "分身程序或账户不一致"
        );
        if self.session != peer.session {
            ensure!(
                controller.session == unsafe { WTSGetActiveConsoleSessionId() }
                    && super::endpoint_roles(controller.identity.elevated, child.identity.elevated),
                "请在分身内以普通用户打开护肝酱"
            );
        } else {
            ensure!(
                self.identity.elevated == peer.identity.elevated,
                "权限不一致"
            );
        }
        Ok(peer)
    }

    pub(super) fn connected(&self, pipe: HANDLE, console: u32, server: bool) -> Result<()> {
        self.verify(console)?;
        ensure!(
            endpoint(pipe, server)? == (self.pid, self.session),
            "代理端点已变化"
        );
        // Querying PID alone does not prove the pipe is still connected.
        unsafe {
            ok(PeekNamedPipe(
                pipe,
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                null_mut(),
            ))?;
        }
        Ok(())
    }

    pub(super) fn restricted_pipe(
        &self,
        create: impl FnOnce(&SECURITY_ATTRIBUTES) -> HANDLE,
    ) -> Result<OwnedHandle> {
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_WRITE_DATA, SYNCHRONIZE,
        };
        let mut storage = [0u32; 64];
        let acl = storage.as_mut_ptr().cast::<ACL>();
        let mut descriptor = SECURITY_DESCRIPTOR::default();
        let security = std::ptr::from_mut(&mut descriptor).cast();
        let mut sid = self.identity.sid;
        // Absolute descriptor and its ACL live through CreateNamedPipeW.
        // Do not grant GENERIC_WRITE (also FILE_CREATE_PIPE_INSTANCE).
        unsafe {
            ok(InitializeAcl(
                acl,
                size_of_val(&storage) as u32,
                ACL_REVISION,
            ))?;
            ok(AddAccessAllowedAce(
                acl,
                ACL_REVISION,
                FILE_READ_DATA | FILE_WRITE_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                sid.as_mut_ptr().cast(),
            ))?;
            ok(InitializeSecurityDescriptor(security, 1))?;
            ok(SetSecurityDescriptorDacl(security, 1, acl, 0))?;
        }
        Ok(own(create(&SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: security,
            bInheritHandle: 0,
        }))?)
    }
}

fn endpoint(pipe: HANDLE, server: bool) -> Result<(u32, u32)> {
    let (mut pid, mut session) = (0, 0);
    unsafe {
        if server {
            ok(GetNamedPipeClientProcessId(pipe, &mut pid))?;
            ok(GetNamedPipeClientSessionId(pipe, &mut session))?;
        } else {
            ok(GetNamedPipeServerProcessId(pipe, &mut pid))?;
            ok(GetNamedPipeServerSessionId(pipe, &mut session))?;
        }
    }
    Ok((pid, session))
}
