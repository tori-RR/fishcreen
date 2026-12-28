use super::Settings;
use crate::native;
use gpui_kit::{
    base::{Toast, ToastTransitionStatus},
    component::{
        button::{Button, ButtonVariants},
        ActiveTheme, Icon, IconName, Sizable,
    },
    div,
    prelude::FluentBuilder,
    rems, AppContext, Context, Div, InteractiveElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Task,
};
use semver::Version;
use serde::Deserialize;
use std::time::Duration;

const RELEASE_PAGE: &str = "https://github.com/tori-RR/fishcreen/releases/latest";
const INVALID_RELEASE: &str = "无法识别 GitHub 返回的正式版信息";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

fn stable_version(body: &[u8]) -> Result<Version, &'static str> {
    let release: Release = serde_json::from_slice(body).map_err(|_| INVALID_RELEASE)?;
    let tag = release.tag_name.trim();
    let version =
        Version::parse(tag.strip_prefix(['v', 'V']).unwrap_or(tag)).map_err(|_| INVALID_RELEASE)?;
    if release.draft || release.prerelease || !version.pre.is_empty() {
        return Err(INVALID_RELEASE);
    }
    Ok(version)
}

enum ReleaseStatus {
    Current,
    Available,
    Failed,
}

pub(super) struct ReleaseNotice {
    message: SharedString,
    status: ReleaseStatus,
    expires: Option<Task<()>>,
}

impl Settings {
    fn notice_timer(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |this, cx| {
                this.release_notice = None;
                cx.notify();
            });
        })
    }

    fn show_release(&mut self, result: Result<Version, &'static str>, cx: &mut Context<Self>) {
        let current = Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo package version");
        let (message, status) = match result {
            Ok(latest) if latest.cmp_precedence(&current).is_gt() => (
                format!("发现版本 {latest}").into(),
                ReleaseStatus::Available,
            ),
            Ok(_) => ("已是最新".into(), ReleaseStatus::Current),
            Err(message) => (message.into(), ReleaseStatus::Failed),
        };
        self.release_notice = Some(ReleaseNotice {
            message,
            status,
            expires: Some(Self::notice_timer(cx)),
        });
        cx.notify();
    }

    pub(super) fn release_notice(&self, cx: &Context<Self>) -> Option<Div> {
        let notice = self.release_notice.as_ref()?;
        let (icon, color) = match notice.status {
            ReleaseStatus::Current => (IconName::CircleCheck, cx.theme().success),
            ReleaseStatus::Failed => (IconName::CircleX, cx.theme().danger),
            ReleaseStatus::Available => (IconName::Info, cx.theme().info),
        };
        let toast = Toast::new("release-notice")
            .transition_status(ToastTransitionStatus::Present)
            .occlude()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_2()
            .min_h(rems(3.))
            .max_w(rems(23.))
            .text_sm()
            .bg(cx.theme().tokens.popover)
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(cx.theme().border)
            .shadow_lg()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if let Some(notice) = &mut this.release_notice {
                    // Dropping the task cancels it. Leaving starts a fresh three seconds.
                    notice.expires = (!hovered).then(|| Self::notice_timer(cx));
                }
            }))
            .child(Icon::new(icon).text_color(color))
            .child(notice.message.clone())
            .when(matches!(notice.status, ReleaseStatus::Available), |toast| {
                toast.child(
                    Button::new("open-release")
                        .secondary()
                        .small()
                        .icon(IconName::Github)
                        .label("查看")
                        .on_click(|_, _, cx| cx.open_url(RELEASE_PAGE)),
                )
            });
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(toast),
        )
    }

    pub(super) fn check_release(&mut self, cx: &mut Context<Self>) {
        if self.checking_release {
            return;
        }
        self.release_notice = None;
        self.checking_release = true;
        cx.notify();
        let check = cx.background_spawn(async {
            native::github::latest_release().and_then(|body| stable_version(&body))
        });
        cx.spawn(async move |this, cx| {
            let result = check.await;
            let _ = this.update(cx, |this, cx| {
                this.checking_release = false;
                this.show_release(result, cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{base::Root, px, size, test::TestWindowExt, TestAppContext};

    #[test]
    fn compares_release_tags_by_semantic_version() {
        let parse = |tag| {
            let json = serde_json::json!({"tag_name":tag, "draft":false, "prerelease":false});
            stable_version(&serde_json::to_vec(&json).unwrap()).unwrap()
        };
        assert!(parse("v2.10.0") > parse("2.9.9"));
        assert_eq!(parse("V2.0.2"), parse("2.0.2"));
        assert_eq!(
            parse("v2.0.2+build").cmp_precedence(&parse("2.0.2")),
            std::cmp::Ordering::Equal
        );
    }

    #[test]
    fn rejects_unpublished_or_invalid_release_data() {
        for body in [
            r#"{"tag_name":"v3.0.0","draft":true,"prerelease":false}"#,
            r#"{"tag_name":"v3.0.0","draft":false,"prerelease":true}"#,
            r#"{"tag_name":"v3.0.0-rc.1","draft":false,"prerelease":false}"#,
            r#"{"tag_name":"latest","draft":false,"prerelease":false}"#,
            r#"{"message":"Not Found"}"#,
            "<html>Proxy error</html>",
        ] {
            assert_eq!(stable_version(body.as_bytes()), Err(INVALID_RELEASE));
        }
    }

    #[gpui_kit::test]
    fn release_notice_centers_below_header_and_waits_three_seconds_after_hover(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
        let mut content = None;
        let handle = cx.open_window(size(px(420.), px(520.)), |window, cx| {
            let view = cx.new(|cx| {
                let mut view = Settings::new(
                    super::super::sample(),
                    false,
                    async_channel::unbounded().0,
                    window,
                    cx,
                );
                view.checking_release = true;
                view
            });
            content = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = content.unwrap();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let version = window.find("check-release");
            assert_eq!(version.disabled(), Some(true));
            assert!(version.bounds().right() <= window.find("github").bounds().left());
            assert!(
                window.find("github").bounds().right() <= window.find("restore").bounds().left()
            );
            view.update(cx, |s, _| s.checking_release = false);
            let current = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
            let newer = Version::new(current.major + 1, 0, 0);
            let message = |cx: &gpui_kit::App| {
                view.read(cx)
                    .release_notice
                    .as_ref()
                    .unwrap()
                    .message
                    .clone()
            };
            for (result, expected) in [
                (Err("网络不可用"), "网络不可用"),
                (Ok(Version::new(0, 0, 0)), "已是最新"),
                (Ok(current), "已是最新"),
            ] {
                view.update(cx, |s, cx| s.show_release(result, cx));
                window.render_frame(cx);
                assert_eq!(message(cx).as_ref(), expected);
                assert!(window.find("release-notice").visible());
                assert!(window.try_find("open-release").is_none());
            }
            view.update(cx, |s, cx| s.show_release(Ok(newer.clone()), cx));
            window.render_frame(cx);
            assert_eq!(message(cx).as_ref(), format!("发现版本 {newer}"));
            let notice = window.find("release-notice").bounds();
            assert!((notice.center().x - px(210.)).abs() <= px(1.));
            assert!(notice.top() >= window.find("restore").bounds().bottom());
            assert!(notice.top() < window.find("monitor").bounds().top());
            assert_eq!(window.find("open-release").label(), Some("查看"));
        })
        .unwrap();
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.update_window(handle.into(), |_, window, cx| {
            window.hover("release-notice", cx)
        })
        .unwrap();
        cx.executor().advance_clock(Duration::from_secs(4));
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.hover("open-release", cx)
        })
        .unwrap();
        cx.executor().advance_clock(Duration::from_secs(4));
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("open-release", cx);
            window.hover("github", cx);
        })
        .unwrap();
        assert_eq!(cx.opened_url().as_deref(), Some(RELEASE_PAGE));
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(2999));
        cx.update(|cx| assert!(view.read(cx).release_notice.is_some()));
        cx.executor().advance_clock(Duration::from_millis(1));
        cx.update(|cx| assert!(view.read(cx).release_notice.is_none()));
        view.update(cx, |s, cx| s.show_release(Err("网络不可用"), cx));
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(3));
        cx.update(|cx| assert!(view.read(cx).release_notice.is_none()));
    }
}
