//! One launch per process. Decode away from the event loop while the session connects.
use std::sync::Arc;

use gpui::{
    App, AppContext, Corners, Global, InteractiveElement, IntoElement, ParentElement, RenderImage,
    Styled, Window, canvas, div,
};
use wacore::time::Instant;

use crate::theme::ActiveProductTheme;

const LENGTH: std::time::Duration = std::time::Duration::from_millis(2600);

struct Opening {
    until: Instant,
    frames: Option<Arc<RenderImage>>,
}
impl Global for Opening {}

pub fn start(cx: &mut App) {
    if !cfg!(target_os = "macos") || cx.reduce_motion() {
        return;
    }
    cx.set_global(Opening {
        until: Instant::now() + LENGTH,
        frames: None,
    });
    cx.spawn(async move |cx| {
        let decoded = cx
            .background_spawn(async {
                crate::components::message_bubble::decode_sticker(include_bytes!(
                    "../../../peach/Relay.webp"
                ))
            })
            .await;
        cx.update(|cx| {
            if cx.try_global::<Opening>().is_none() {
                return;
            }
            match decoded {
                Ok(frames) if frames.frame_count() > 0 => {
                    cx.set_global(Opening {
                        until: Instant::now() + LENGTH,
                        frames: Some(frames),
                    });
                }
                _ => {
                    cx.remove_global::<Opening>();
                }
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

pub fn overlay(
    window: &mut Window,
    cx: &mut App,
    interrupted: bool,
) -> Option<impl IntoElement + use<>> {
    let opening = cx.try_global::<Opening>()?;
    let remaining = opening.until.saturating_duration_since(Instant::now());
    if interrupted || cx.reduce_motion() || remaining.is_zero() {
        if let Some(frames) = cx.remove_global::<Opening>().frames {
            window.defer(cx, move |window, cx| cx.drop_image(frames, Some(window)));
        }
        return None;
    }
    window.request_animation_frame();
    let product = cx.product();
    let metrics = product.metrics;
    let logo = opening.frames.clone().map(|image| {
        // The last pose holds. Skip late frames instead of slowing down the opening.
        let elapsed = LENGTH.saturating_sub(remaining).as_secs_f32();
        let index = ((elapsed * 60.) as usize).min(image.frame_count() - 1);
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                if let Err(error) =
                    window.paint_image(bounds, bounds, Corners::default(), image, index, false)
                {
                    log::debug!("opening image unavailable: {error}");
                }
            },
        )
        .size(gpui::rems(11.))
    });
    Some(
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .bg(product.hsla(product.palette.scrim))
            .opacity((remaining.as_secs_f32() / 0.4).clamp(0., 1.))
            .children(logo.map(|logo| {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(metrics.space_lg())
                    .child(logo)
                    .child(
                        div()
                            .text_size(metrics.text_title())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(product.hsla(product.palette.on_scrim))
                            .child("PeachsApp"),
                    )
            })),
    )
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[gpui::test]
    fn launch_paints_motion_then_releases_the_frames(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::init(cx);
            start(cx);
        });
        cx.run_until_parked();
        let frames = cx.read(|cx| cx.global::<Opening>().frames.clone().unwrap());
        assert!(frames.frame_count() > 1);
        assert_ne!(
            frames.as_bytes(0),
            frames.as_bytes(frames.frame_count() - 1)
        );
        // GPUI's atlas probe checks *all* frames. Use a one-frame clip
        // for the paint/eviction assertions so scheduler speed is immaterial.
        let still =
            image::RgbaImage::from_raw(288, 288, frames.as_bytes(0).unwrap().to_vec()).unwrap();
        let frames = Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
            still
        )]));
        cx.update(|cx| cx.global_mut::<Opening>().frames = Some(frames.clone()));
        let handle = cx.open_window(gpui::size(gpui::px(800.), gpui::px(640.)), |_, cx| {
            crate::app::WhatsAppApp::new(cx)
        });
        let mut view = gpui::VisualTestContext::from_window(handle.into(), cx);
        view.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.has_image_atlas_entry(&frames));
            cx.global_mut::<Opening>().until = Instant::now();
            window.simulate_next_frame(cx);
        });
        view.run_until_parked();
        view.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        view.run_until_parked();
        assert!(view.read(|cx| cx.try_global::<Opening>().is_none()));
        assert!(!view.update(|window, _| window.has_image_atlas_entry(&frames)));
    }
}
