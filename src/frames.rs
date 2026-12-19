//! One window subscription per invocation. A returned sourceSeq is not an input frame.
#[cfg(windows)]
use crate::yomori::Backend;
use crate::{
    window::{Frame, Target, fresh},
    yomori::Local,
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
#[cfg(windows)]
use image::RgbImage;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    #[default]
    D3d11,
    Png,
}

pub struct Source<'a> {
    api: &'a Local,
    target: &'a Target,
    live: bool,
    area: [u32; 4],
    previous: Option<Value>,
    #[cfg(windows)]
    stream: Option<Stream<'a>>,
}
impl Source<'_> {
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
        let (meta, pixels) = match t.transport {
            Transport::Png => {
                let access = if self.live { "control" } else { "observe" };
                let mut args = json!({"channel_id":t.channel_id,"process_exe":t.process_exe,"adapter_luid":t.adapter_luid,"access":access});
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
                (
                    m.clone(),
                    image::load_from_memory_with_format(&png, image::ImageFormat::Png)?
                        .crop_imm(x, y, w, h)
                        .into_rgb8(),
                )
            }
            #[cfg(windows)]
            Transport::D3d11 => self.stream.as_mut().context("no stream")?.read(after)?,
            #[cfg(not(windows))]
            Transport::D3d11 => anyhow::bail!("D3D11 requires Windows"),
        };
        fresh(&meta)?;
        ensure!(
            meta["channelId"] == t.channel_id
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
        Ok(Frame { meta, pixels })
    }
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
    #[cfg(windows)]
    let stream = if t.transport == Transport::D3d11 {
        Some(Stream::open(api, t, live, area)?)
    } else {
        None
    };
    let mut source = Source {
        api,
        target: t,
        live,
        area,
        previous: None,
        #[cfg(windows)]
        stream,
    };
    let result = work(&mut source);
    #[cfg(windows)]
    if let Some(mut stream) = source.stream.take()
        && let Err(close) = stream.close()
    {
        if let Err(work) = result {
            anyhow::bail!("{work}; frame stream close unconfirmed: {close}");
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
}
#[cfg(windows)]
impl<'a> Stream<'a> {
    fn open(api: &'a Local, t: &Target, live: bool, area: [u32; 4]) -> Result<Self> {
        let reader = crate::gpu::Reader::new(t.adapter_luid.parse()?, t.size, area)?;
        let open=api.call("yomori_window_frames_open",json!({"channel_id":t.channel_id,"process_exe":t.process_exe,"adapter_luid":t.adapter_luid,"format":"d3d11","access":if live{"control"}else{"observe"}}))?;
        ensure!(
            open["stream"].as_str().is_some_and(|s| !s.is_empty()),
            "no stream id"
        );
        let s = Self {
            api,
            open,
            reader: Some(reader),
            last: 0,
            pinned: None,
            closed: false,
        };
        let o = &s.open;
        ensure!(
            o["channelId"] == t.channel_id
                && o["sessionGeneration"]
                    .as_str()
                    .is_some_and(|g| !g.is_empty())
                && o["scope"] == "window"
                && o["adapterLuid"] == t.adapter_luid
                && o["width"] == t.size[0]
                && o["height"] == t.size[1]
                && o["format"] == "d3d11"
                && o["forInput"] == live,
            "window stream identity mismatch"
        );
        Ok(s)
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
