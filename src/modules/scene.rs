//! Frame-local matching shared by all activity transports. No capture or input rights.
use crate::{
    anchors::anchor,
    event::{Graph, Node},
    recognition::Template,
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;

fn within(n: &Node, [ax, ay, aw, ah]: [u32; 4]) -> bool {
    let inside = |[x, y, w, h]: [u32; 4]| {
        x >= ax
            && y >= ay
            && x.saturating_add(w) <= ax.saturating_add(aw)
            && y.saturating_add(h) <= ay.saturating_add(ah)
    };
    n.region.is_some_and(inside)
        && n.anchors
            .iter()
            .chain(&n.any_anchors)
            .all(|a| inside(a.region))
}

pub(crate) fn matches_node(n: &Node, img: &RgbImage, area: [u32; 4]) -> Result<bool> {
    let matches = |[x, y, w, h]: [u32; 4],
                   white,
                   mask,
                   digest: &str,
                   adaptive: bool,
                   template: Option<&Template>|
     -> Result<bool> {
        let local = [
            x.checked_sub(area[0]).context("anchor outside area")?,
            y.checked_sub(area[1]).context("anchor outside area")?,
            w,
            h,
        ];
        if let Some(t) = template {
            return if adaptive {
                t.matches_overlay(img, local)
            } else {
                t.matches(img, local)
            };
        }
        Ok(anchor(img, local, white, mask)?.as_deref() == Some(digest))
    };
    if !matches(
        n.region.context("missing region")?,
        n.white_text,
        n.mask,
        n.sha256.as_deref().context("no digest")?,
        false,
        n.template.as_ref(),
    )? {
        return Ok(false);
    }
    for a in &n.anchors {
        if !matches(
            a.region,
            a.white_text,
            a.mask,
            &a.sha256,
            a.adaptive_contrast,
            a.template.as_ref(),
        )? {
            return Ok(false);
        }
    }
    for a in &n.any_anchors {
        if matches(
            a.region,
            a.white_text,
            a.mask,
            &a.sha256,
            false,
            a.template.as_ref(),
        )? {
            return Ok(true);
        }
    }
    Ok(n.any_anchors.is_empty())
}

pub(crate) fn hit<'a>(g: &'a Graph, img: &RgbImage, area: [u32; 4]) -> Result<&'a Node> {
    let mut found = None;
    for n in &g.nodes {
        if n.call.is_none() && within(n, area) && matches_node(n, img, area)? {
            ensure!(found.is_none(), "ambiguous screen; handoff");
            found = Some(n);
        }
    }
    found.context("unknown screen; handoff")
}

pub(crate) fn previous_only(
    graph: &Graph,
    previous: Option<&Node>,
    image: &RgbImage,
    area: [u32; 4],
) -> Result<bool> {
    let Some(last) = previous else {
        return Ok(false);
    };
    if !matches_node(last, image, area)? {
        return Ok(false);
    }
    for other in &graph.nodes {
        if other.call.is_none() && !std::ptr::eq(other, last) && within(other, area) {
            ensure!(
                !matches_node(other, image, area)?,
                "ambiguous transition; handoff"
            );
        }
    }
    Ok(true)
}

pub(crate) fn confirm(
    graph: &Graph,
    previous: Option<&Node>,
    expected: &Node,
    image: &RgbImage,
    area: [u32; 4],
) -> Result<()> {
    if let Some(last) = previous {
        ensure!(
            !matches_node(last, image, area)?,
            "previous screen returned; handoff"
        );
    }
    ensure!(
        hit(graph, image, area)?.id == expected.id,
        "unstable screen; handoff"
    );
    Ok(())
}
