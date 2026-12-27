//! Fixed, reviewed game icons. Never construct a request from a local or online game name.
use super::*;
use std::io::Read;

const INDEX: &str = include_str!("../../../catalog/game-icons.txt");

struct Entry {
    name: &'static str,
    asset: &'static str,
    digest: &'static str,
}

impl Entry {
    fn parse(row: &'static str) -> Option<Self> {
        let mut fields = row.rsplitn(4, ' ');
        let digest = fields.next()?;
        let asset = fields.next()?;
        fields.next()?.parse::<u32>().ok()?; // Source page ID, for manual review only.
        let name = fields.next()?;
        let (stem, ext) = asset.split_once('.')?;
        if stem.len() != 32
            || !matches!(ext, "png" | "jpg")
            || digest.len() != 64
            || !stem
                .bytes()
                .chain(digest.bytes())
                .all(|b| b.is_ascii_hexdigit())
        {
            return None;
        }
        Some(Self {
            name,
            asset,
            digest,
        })
    }

    fn decode(&self, bytes: &[u8]) -> Option<egui::ColorImage> {
        decode(bytes, self.digest)
    }
}

fn decode(bytes: &[u8], digest: &str) -> Option<egui::ColorImage> {
    // Reject unexpected bytes before dispatching to any image decoder.
    if bytes.len() > titles::LIMIT || plugins::hash(bytes) != digest {
        return None;
    }
    let icon = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    if (icon.width(), icon.height()) != (270, 270) {
        return None;
    }
    let rgba = icon.thumbnail(88, 88).to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [88, 88],
        rgba.as_raw(),
    ))
}

impl Entry {
    fn cache_key(&self) -> String {
        format!("game-icon-{}.png", self.digest)
    }

    fn download(&self, client: &reqwest::blocking::Client) -> Option<egui::ColorImage> {
        let url = format!(
            "https://img-tc.tapimg.com/market/images/{}/_tap_appicon.jpg",
            self.asset
        );
        let response = client.get(url).send().ok()?;
        if !response.status().is_success() {
            return None;
        }
        let mut bytes = Vec::new();
        response
            .take(titles::LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        let icon = self.decode(&bytes)?;
        let _ = titles::cache(&self.cache_key(), &bytes);
        Some(icon)
    }
}

#[derive(Default)]
pub(super) struct Icons {
    pub(super) textures: BTreeMap<&'static str, egui::TextureHandle>,
    pending: Option<Receiver<(&'static str, egui::ColorImage)>>,
}

impl Icons {
    #[cfg(test)]
    pub(super) fn sample_textures(&mut self, ctx: &egui::Context) {
        // Offline layout fixtures: a distinct neutral swatch for each fixed asset.
        for (i, entry) in INDEX.lines().filter_map(Entry::parse).enumerate() {
            let pixel = [154, 171, 184_u8.wrapping_add(i as u8), 255];
            let image = egui::ColorImage::from_rgba_unmultiplied([1, 1], &pixel);
            self.textures.insert(
                entry.name,
                ctx.load_texture("fixture", image, egui::TextureOptions::LINEAR),
            );
        }
    }

    pub(super) fn refresh(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let (send, recv) = mpsc::channel();
        self.pending = Some(recv);
        std::thread::spawn(move || {
            // Complete the local pass before starting any network I/O. Selection, search,
            // installed games and scrolling never influence the list or request order.
            let mut missing = Vec::new();
            for entry in INDEX.lines().filter_map(Entry::parse) {
                if let Some(icon) = titles::cached(&entry.cache_key())
                    .ok()
                    .and_then(|b| entry.decode(&b))
                {
                    if send.send((entry.name, icon)).is_err() {
                        return;
                    }
                } else {
                    missing.push(entry);
                }
            }
            if missing.is_empty() {
                return;
            }
            let Ok(client) = reqwest::blocking::Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(4))
                .build()
            else {
                return;
            };
            let mut failures = 0;
            for entry in missing {
                if let Some(icon) = entry.download(&client) {
                    if send.send((entry.name, icon)).is_err() {
                        break;
                    }
                    failures = 0;
                } else {
                    failures += 1;
                    if failures == 3 {
                        break;
                    }
                }
            }
        });
    }

    pub(super) fn tick(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.pending else {
            return;
        };
        loop {
            match rx.try_recv() {
                Ok((name, image)) => {
                    self.textures.insert(
                        name,
                        ctx.load_texture("game-icon", image, egui::TextureOptions::LINEAR),
                    );
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(180));
                    break;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verified_png_decodes_to_double_resolution_and_tampering_is_rejected() {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(270, 270)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        let mut bytes = bytes.into_inner();
        let digest = plugins::hash(&bytes);
        let image = decode(&bytes, &digest).unwrap();
        assert_eq!(image.size, [88, 88]);
        bytes[0] ^= 1;
        assert!(decode(&bytes, &digest).is_none());
    }
    #[test]
    fn pins_are_unique_and_match_the_bundled_titles_only() {
        let bundled = titles::Titles::bundled();
        let mut names = std::collections::BTreeSet::new();
        let mut hashes = std::collections::BTreeSet::new();
        for row in INDEX.lines() {
            let entry = Entry::parse(row).unwrap();
            assert!(bundled.all().any(|n| n == entry.name));
            assert!(names.insert(entry.name) && hashes.insert(entry.digest));
            assert!(
                entry
                    .decode(include_bytes!("../../../docs/assets/savemyliver-icon.png"))
                    .is_none()
            );
        }
        assert!(!names.is_empty());
        assert!(Entry::parse("demo 1 ../other.png bad").is_none());
    }
}
