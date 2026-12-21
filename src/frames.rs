//! Window or desktop frame acquisition across Yomori v1 and v2 MCP protocols.
#[cfg(windows)]
use crate::yomori::Backend;
use crate::{
    window::{Frame, Target, fresh},
    yomori::Local,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::RgbImage;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, Default, PartialEq, Eq, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    #[default]
    Auto,
    D3d11,
    Png,
}

enum SourceMode<'a> {
    PngV1,
    ScreenshotV2 {
        prefer_window: bool,
    },
    #[cfg(windows)]
    D3d11(Stream<'a>),
    #[cfg(not(windows))]
    _Phantom(std::marker::PhantomData<&'a ()>),
}

pub struct Source<'a> {
    api: &'a Local,
    target: &'a Target,
    live: bool,
    area: [u32; 4],
    previous: Option<Value>,
    mode: SourceMode<'a>,
}

impl Source<'_> {
    pub fn transport_name(&self) -> &'static str {
        match &self.mode {
            SourceMode::PngV1 => "png_v1",
            SourceMode::ScreenshotV2 { .. } => "screenshot_v2",
            #[cfg(windows)]
            SourceMode::D3d11(_) => "d3d11",
            #[cfg(not(windows))]
            SourceMode::_Phantom(_) => unreachable!(),
        }
    }

    pub fn set_area(&mut self, area: [u32; 4]) -> Result<()> {
        let [x, y, w, h] = area;
        ensure!(
            w > 0
                && h > 0
                && x.saturating_add(w) <= self.target.size[0]
                && y.saturating_add(h) <= self.target.size[1],
            "invalid capture area"
        );
        if self.area == area {
            return Ok(());
        }
        #[cfg(windows)]
        if let SourceMode::D3d11(stream) = &mut self.mode {
            stream.set_area(area)?;
        }
        self.area = area;
        Ok(())
    }

    pub fn next(&mut self) -> Result<Frame> {
        self.next_with_lease(None, None)
    }

    pub fn next_with_lease(&mut self, lease: Option<&str>, after: Option<u64>) -> Result<Frame> {
        ensure!(
            after.is_none() || lease.is_some(),
            "input fence requires lease"
        );
        ensure!(self.live || lease.is_none(), "lease on observe stream");
        let t = self.target;
        match &mut self.mode {
            SourceMode::PngV1 => {
                let exe = t
                    .process_exe
                    .as_deref()
                    .context("process_exe required for legacy window screenshot")?;
                let luid = t
                    .adapter_luid
                    .as_deref()
                    .context("adapter_luid required for legacy window screenshot")?;
                let access = if self.live { "control" } else { "observe" };
                let mut args = json!({
                    "channel_id": t.channel_id,
                    "process_exe": exe,
                    "adapter_luid": luid,
                    "access": access
                });
                if let Some(key) = lease {
                    args["lease_id"] = json!(key);
                }
                if let Some(seq) = after {
                    args["after_input_sequence"] = json!(seq);
                }
                let r = self.api.capture(args)?;
                let m = &r["structuredContent"];
                ensure!(
                    m["access"] == access
                        && m["forInput"] == self.live
                        && m["width"] == t.size[0]
                        && m["height"] == t.size[1],
                    "invalid window frame"
                );
                let png =
                    STANDARD.decode(r["content"][0]["data"].as_str().context("missing image")?)?;
                let decoder = image::io::Reader::with_format(
                    std::io::Cursor::new(&png),
                    image::ImageFormat::Png,
                );
                ensure!(
                    decoder.into_dimensions()? == t.size.into(),
                    "image dimensions changed"
                );
                let [x, y, w, h] = self.area;
                let pixels = image::load_from_memory_with_format(&png, image::ImageFormat::Png)?
                    .crop_imm(x, y, w, h)
                    .into_rgb8();
                self.validate_v1_meta(m)?;
                Ok(Frame {
                    meta: m.clone(),
                    pixels,
                })
            }
            SourceMode::ScreenshotV2 { prefer_window } => {
                let mut attempt = 0u8;
                loop {
                    let (mut meta, pixels) =
                        capture_v2_once(self.api, t, self.area, prefer_window)?;
                    fresh(&meta)?;
                    ensure!(
                        meta["channelId"] == t.channel_id,
                        "screenshot channel mismatch"
                    );
                    if let Some(prev) = &self.previous {
                        let prev_seq = prev["frameSeq"].as_u64().unwrap_or(0);
                        let next_seq = meta["frameSeq"].as_u64().unwrap_or(0);
                        let prev_ts = prev["capturedAtMs"].as_u64().unwrap_or(0);
                        let next_ts = meta["capturedAtMs"].as_u64().unwrap_or(0);
                        let advanced =
                            next_seq > prev_seq || (next_seq == prev_seq && next_ts > prev_ts);
                        if !advanced {
                            if attempt < 3 {
                                attempt += 1;
                                std::thread::sleep(std::time::Duration::from_millis(25));
                                continue;
                            }
                            bail!("window changed or reused frame");
                        }
                    }
                    meta["clientOrigin"] = json!(t.client_origin);
                    self.previous = Some(meta.clone());
                    return Ok(Frame { meta, pixels });
                }
            }
            #[cfg(windows)]
            SourceMode::D3d11(stream) => {
                let (meta, pixels) = stream.read(after)?;
                if stream.v2_open {
                    fresh(&meta)?;
                    ensure!(meta["channelId"] == t.channel_id, "invalid frame identity");
                    if let Some(p) = &self.previous {
                        let prev_seq = p["sourceSeq"]
                            .as_u64()
                            .or_else(|| p["frameSeq"].as_u64())
                            .unwrap_or(0);
                        let next_seq = meta["sourceSeq"]
                            .as_u64()
                            .or_else(|| meta["frameSeq"].as_u64())
                            .unwrap_or(0);
                        ensure!(next_seq > prev_seq, "window changed or reused frame");
                    }
                    self.previous = Some(meta.clone());
                } else {
                    self.validate_v1_meta(&meta)?;
                }
                Ok(Frame { meta, pixels })
            }
            #[cfg(not(windows))]
            SourceMode::_Phantom(_) => unreachable!(),
        }
    }

    fn validate_v1_meta(&mut self, meta: &Value) -> Result<()> {
        fresh(meta)?;
        ensure!(
            meta["channelId"] == self.target.channel_id
                && meta["frameSeq"].as_u64().is_some_and(|s| s > 0)
                && ["windowBinding", "sessionGeneration"]
                    .iter()
                    .all(|k| meta[*k].as_str().is_some_and(|s| !s.is_empty())),
            "invalid frame identity"
        );
        if let Some(p) = &self.previous {
            ensure!(
                p["sessionGeneration"] == meta["sessionGeneration"]
                    && p["windowBinding"] == meta["windowBinding"]
                    && p["frameSeq"].as_u64() < meta["frameSeq"].as_u64(),
                "window changed or reused frame"
            );
        }
        self.previous = Some(meta.clone());
        Ok(())
    }
}

fn capture_v2_once(
    api: &Local,
    t: &Target,
    area: [u32; 4],
    prefer_window: &mut bool,
) -> Result<(Value, RgbImage)> {
    let [ax, ay, aw, ah] = area;
    if *prefer_window && let Some(exe) = t.process_exe.as_deref() {
        match api.screenshot(json!({
            "channel": t.channel_id,
            "process_exe": exe
        })) {
            Ok((meta, b64)) => {
                let png = STANDARD.decode(b64)?;
                let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png)?;
                if img.width() == t.size[0] && img.height() == t.size[1] {
                    let pixels = if area == [0, 0, t.size[0], t.size[1]] {
                        img.into_rgb8()
                    } else {
                        img.crop_imm(ax, ay, aw, ah).into_rgb8()
                    };
                    return Ok((meta, pixels));
                }
                *prefer_window = false;
            }
            Err(_) => {
                *prefer_window = false;
            }
        }
    }
    let crop = [
        t.client_origin[0].saturating_add(ax),
        t.client_origin[1].saturating_add(ay),
        aw,
        ah,
    ];
    let (meta, b64) = api.screenshot(json!({
        "channel": t.channel_id,
        "xywh": crop
    }))?;
    let png = STANDARD.decode(b64)?;
    let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png)?;
    ensure!(
        img.width() == aw && img.height() == ah,
        "screenshot dimensions changed ({}x{} != {}x{})",
        img.width(),
        img.height(),
        aw,
        ah
    );
    Ok((meta, img.into_rgb8()))
}

pub fn with_source(
    api: &Local,
    t: &Target,
    live: bool,
    area: [u32; 4],
    work: impl FnOnce(&mut Source) -> Result<Value>,
) -> Result<Value> {
    let [x, y, w, h] = area;
    ensure!(
        w > 0 && h > 0 && x.saturating_add(w) <= t.size[0] && y.saturating_add(h) <= t.size[1],
        "invalid capture area"
    );
    let proto = api.protocol()?;
    let mode = match t.transport {
        Transport::Auto => {
            #[cfg(windows)]
            {
                if proto.frames_open_v2 && proto.frames {
                    match Stream::open(api, t, live, area, true) {
                        Ok(stream) => SourceMode::D3d11(stream),
                        Err(err) if proto.screenshot_v2 => {
                            let _ = err;
                            SourceMode::ScreenshotV2 {
                                prefer_window: t.process_exe.is_some(),
                            }
                        }
                        Err(err) => return Err(err),
                    }
                } else if proto.screenshot_v2 {
                    SourceMode::ScreenshotV2 {
                        prefer_window: t.process_exe.is_some(),
                    }
                } else if proto.window_frames_open_v1
                    && proto.frames
                    && t.adapter_luid.is_some()
                    && t.process_exe.is_some()
                {
                    SourceMode::D3d11(Stream::open(api, t, live, area, false)?)
                } else if proto.window_screenshot_v1 {
                    SourceMode::PngV1
                } else {
                    bail!("no supported Yomori capture tool available");
                }
            }
            #[cfg(not(windows))]
            {
                if proto.screenshot_v2 {
                    SourceMode::ScreenshotV2 {
                        prefer_window: t.process_exe.is_some(),
                    }
                } else if proto.window_screenshot_v1 {
                    SourceMode::PngV1
                } else {
                    bail!("no supported Yomori capture tool available");
                }
            }
        }
        Transport::Png => {
            if proto.window_screenshot_v1 {
                SourceMode::PngV1
            } else if proto.screenshot_v2 {
                SourceMode::ScreenshotV2 {
                    prefer_window: t.process_exe.is_some(),
                }
            } else {
                bail!("Yomori screenshot tool unavailable");
            }
        }
        Transport::D3d11 => {
            #[cfg(windows)]
            {
                if proto.window_frames_open_v1 && proto.frames {
                    SourceMode::D3d11(Stream::open(api, t, live, area, false)?)
                } else if proto.frames_open_v2 && proto.frames {
                    SourceMode::D3d11(Stream::open(api, t, live, area, true)?)
                } else if proto.screenshot_v2 {
                    SourceMode::ScreenshotV2 {
                        prefer_window: t.process_exe.is_some(),
                    }
                } else {
                    bail!("Yomori D3D11 frame stream unavailable");
                }
            }
            #[cfg(not(windows))]
            {
                if proto.screenshot_v2 {
                    SourceMode::ScreenshotV2 {
                        prefer_window: t.process_exe.is_some(),
                    }
                } else {
                    bail!("D3D11 requires Windows");
                }
            }
        }
    };
    let mut source = Source {
        api,
        target: t,
        live,
        area,
        previous: None,
        mode,
    };
    let result = work(&mut source);
    #[cfg(windows)]
    if let SourceMode::D3d11(stream) = &mut source.mode
        && let Err(close) = stream.close()
    {
        if let Err(work) = result {
            bail!("{work}; frame stream close unconfirmed: {close}");
        }
        return Err(close.context("frame stream close unconfirmed"));
    }
    result
}

#[cfg(any(windows, test))]
pub fn check_frame<'a>(
    open: &Value,
    f: &'a Value,
    last: u64,
    pinned: Option<&str>,
) -> Result<&'a str> {
    ensure!(
        [
            "channelId",
            "sessionGeneration",
            "stream",
            "adapterLuid",
            "width",
            "height",
            "format"
        ]
        .iter()
        .all(|k| open[*k] == f[*k])
            && f["slotGeneration"] == open["stream"]
            && f["sourceSeq"].as_u64().is_some_and(|n| n > last)
            && f["acquireKey"] == 1
            && f["releaseKey"] == 0,
        "changed GPU slot or stale source"
    );
    let name = f["resource"].as_str().context("missing resource")?;
    ensure!(
        name.strip_prefix(r"Local\YomoriRead_")
            .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            && pinned.is_none_or(|s| s == name),
        "unexpected GPU resource"
    );
    Ok(name)
}
#[cfg(any(windows, test))]
pub fn check_ack(frame: &Value, ack: &Value) -> Result<()> {
    ensure!(
        [
            "stream",
            "channelId",
            "sessionGeneration",
            "sourceSeq",
            "capturedAtMs"
        ]
        .iter()
        .all(|k| ack[*k] == frame[*k]),
        "unconfirmed frame delivery"
    );
    Ok(())
}
#[cfg(windows)]
struct Stream<'a> {
    api: &'a Local,
    open: Value,
    reader: Option<crate::gpu::Reader>,
    last: u64,
    pinned: Option<String>,
    closed: bool,
    v2_open: bool,
}
#[cfg(windows)]
impl<'a> Stream<'a> {
    fn open(api: &'a Local, t: &Target, live: bool, area: [u32; 4], v2_open: bool) -> Result<Self> {
        let open = if v2_open {
            let scope = if t.process_exe.is_some() {
                "window"
            } else {
                "channel"
            };
            let mut req = json!({
                "action": "open",
                "channel_id": t.channel_id,
                "scope": scope,
                "format": "d3d11",
                "access": if live { "control" } else { "observe" }
            });
            if let Some(exe) = t.process_exe.as_deref() {
                req["process_exe"] = json!(exe);
            }
            if let Some(luid) = t.adapter_luid.as_deref() {
                req["adapter_luid"] = json!(luid);
            }
            if let Some(wref) = t.window_ref.as_deref() {
                req["window_ref"] = json!(wref);
            }
            api.call("yomori_frames", req)?
        } else {
            let exe = t
                .process_exe
                .as_deref()
                .context("process_exe required for legacy D3D11 window stream")?;
            let luid = t
                .adapter_luid
                .as_deref()
                .context("adapter_luid required for legacy D3D11 window stream")?;
            api.call(
                "yomori_window_frames_open",
                json!({
                    "channel_id": t.channel_id,
                    "process_exe": exe,
                    "adapter_luid": luid,
                    "format": "d3d11",
                    "access": if live { "control" } else { "observe" }
                }),
            )?
        };
        ensure!(
            open["stream"].as_str().is_some_and(|s| !s.is_empty()),
            "no stream id"
        );
        struct CloseOnDrop<'a> {
            api: &'a Local,
            stream: Option<String>,
        }
        impl Drop for CloseOnDrop<'_> {
            fn drop(&mut self) {
                if let Some(stream) = self.stream.take() {
                    let _ = self
                        .api
                        .call("yomori_frames", json!({"action":"close","stream":stream}));
                }
            }
        }
        let mut close_guard = CloseOnDrop {
            api,
            stream: open["stream"].as_str().map(str::to_owned),
        };
        let luid_str = open["adapterLuid"]
            .as_str()
            .or(t.adapter_luid.as_deref())
            .context("missing GPU adapterLuid from stream open")?;
        let luid: i64 = luid_str.parse().context("invalid adapterLuid")?;
        let width = u32::try_from(open["width"].as_u64().context("missing stream width")?)
            .context("stream width out of range")?;
        let height = u32::try_from(open["height"].as_u64().context("missing stream height")?)
            .context("stream height out of range")?;
        ensure!(
            open["channelId"] == t.channel_id
                && open["sessionGeneration"]
                    .as_str()
                    .is_some_and(|g| !g.is_empty())
                && open["format"] == "d3d11"
                && open["forInput"] == live
                && width == t.size[0]
                && height == t.size[1]
                && t.adapter_luid
                    .as_deref()
                    .is_none_or(|a| open["adapterLuid"] == a),
            "window stream identity mismatch"
        );
        if !v2_open {
            ensure!(open["scope"] == "window", "window stream identity mismatch");
        }
        let reader = crate::gpu::Reader::new(luid, [width, height], area)?;
        close_guard.stream = None;
        Ok(Self {
            api,
            open,
            reader: Some(reader),
            last: 0,
            pinned: None,
            closed: false,
            v2_open,
        })
    }
    fn set_area(&mut self, area: [u32; 4]) -> Result<()> {
        self.reader
            .as_mut()
            .context("closed reader")?
            .set_area(area)
    }
    fn read(&mut self, after: Option<u64>) -> Result<(Value, RgbImage)> {
        let mut args = json!({"action":"acquire","stream":self.open["stream"],"after_seq":self.last,"timeout_ms":2000});
        if let Some(seq) = after {
            args["after_input_sequence"] = json!(seq);
        }
        let stream = &self.open["stream"];
        let f = self.api.call("yomori_frames", args)?;
        let name = check_frame(&self.open, &f, self.last, self.pinned.as_deref())?;
        fresh(&f)?;
        let pixels = self.reader.as_mut().context("closed reader")?.read(name)?;
        let ack = self.api.call(
            "yomori_frames",
            json!({"action":"release","stream":stream,"source_seq":f["sourceSeq"]}),
        )?;
        check_ack(&f, &ack)?;
        self.last = f["sourceSeq"].as_u64().context("invalid sequence")?;
        self.pinned = Some(name.to_owned());
        Ok((ack, pixels))
    }
    fn close(&mut self) -> Result<()> {
        if self.closed {
            return Ok(());
        }
        self.reader.take();
        self.closed = true;
        let ack = self.api.call(
            "yomori_frames",
            json!({"action":"close","stream":self.open["stream"]}),
        )?;
        ensure!(
            ack["stream"] == self.open["stream"] && ack["closed"] == true,
            "unconfirmed close"
        );
        Ok(())
    }
}
#[cfg(windows)]
impl Drop for Stream<'_> {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.close();
        }
    }
}
