use super::Settings;
use crate::native;
use gpui_kit::{
    component::{
        button::{Button, ButtonVariants},
        notification::Notification,
        WindowExt,
    },
    AppContext, Context, Window,
};
use semver::Version;
use serde::Deserialize;
use std::cmp::Ordering;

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

fn notification(result: Result<Version, &'static str>) -> Notification {
    let current = Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo package version");
    let latest = match result {
        Ok(version) => version,
        Err(message) => return Notification::error(message).title("检查更新失败"),
    };
    match latest.cmp_precedence(&current) {
        Ordering::Equal => Notification::success(format!("已是最新版 {current}")),
        Ordering::Less => Notification::info(format!("当前版本高于最新正式版 {latest}")),
        Ordering::Greater => {
            Notification::info(format!("发现新版本 {latest}")).action(|_, _, _| {
                Button::new("open-release")
                    .link()
                    .label("查看发布页")
                    .on_click(|_, _, cx| cx.open_url(RELEASE_PAGE))
            })
        }
    }
}

impl Settings {
    pub(super) fn check_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checking_release {
            return;
        }
        self.checking_release = true;
        cx.notify();
        let check = cx.background_spawn(async {
            native::github::latest_release().and_then(|body| stable_version(&body))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = check.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.checking_release = false;
                window.push_notification(notification(result).id::<Release>(), cx);
                cx.notify();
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
            Ordering::Equal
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
    fn release_action_is_only_offered_for_a_newer_version(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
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
            Root::new(view, window, cx)
        });
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let version = window.find("check-release");
            assert_eq!(version.disabled(), Some(true));
            assert!(version.bounds().right() <= window.find("github").bounds().left());
            assert!(
                window.find("github").bounds().right() <= window.find("restore").bounds().left()
            );
            let current = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
            let newer = Version::new(current.major + 1, 0, 0);
            for result in [Err("网络不可用"), Ok(Version::new(0, 0, 0)), Ok(current)] {
                window.push_notification(notification(result).id::<Release>(), cx);
                window.render_frame(cx);
                assert!(window.find("notification").visible());
                assert!(window.try_find("open-release").is_none());
            }
            window.push_notification(notification(Ok(newer)).id::<Release>(), cx);
            window.render_frame(cx);
            assert_eq!(window.notifications(cx).len(), 1);
            let notice = window.find("notification").bounds();
            assert!(notice.top() >= window.find("restore").bounds().bottom());
            assert!(notice.right() <= px(420.));
            assert!(window.find("open-release").visible());
            window.click("open-release", cx);
        })
        .unwrap();
        assert_eq!(cx.opened_url().as_deref(), Some(RELEASE_PAGE));
    }
}
