use super::*;
use gpui_kit::{
    base::{InteractiveElementExt, TestSupportExt},
    component::{
        button::{Button, ButtonVariants},
        h_flex,
        scroll::ScrollableElement,
        switch::Switch,
        tab::{Tab, TabBar},
        tooltip::Tooltip,
        v_flex, ActiveTheme, Disableable, Icon, IconName, Sizable,
    },
    prelude::FluentBuilder,
};

const SELECT_WIDTH: Rems = rems(13.5);

fn slat_sketch(degrees: u32) -> impl IntoElement {
    // Show one blade halfway through its turn, with equal height and depth.
    let projection = crate::overlay_animation::slat_projection(degrees) as f32;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let pad = px(2.);
            let top = bounds.top() + pad;
            let bottom = bounds.bottom() - pad;
            let left = bounds.left() + pad;
            let right = bounds.right() - pad;
            let inset = (bottom - top) * projection;
            let mut path = PathBuilder::stroke(px(1.5));
            path.move_to(point(left + inset, top));
            path.line_to(point(right, top));
            path.line_to(point(right - inset, bottom));
            path.line_to(point(left, bottom));
            if let Ok(path) = path.build() {
                window.paint_path(path, cx.theme().foreground);
            }
        },
    )
    .w(rems(2.5))
    .h(rems(1.2))
    .flex_shrink_0()
}

fn status_dot(active: bool, cx: &App) -> Div {
    div()
        .size_1p5()
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(theme::screen_dot_color(active, cx.theme().is_dark())))
}

impl RenderOnce for ScreenChoice {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        h_flex()
            .w(rems(46.))
            .max_w_full()
            .min_w_0()
            .gap_2()
            .child(status_dot(self.active, cx))
            .child(HoverLabel(self.label))
    }
}

impl ScreenChoice {
    pub(super) fn menu_row(&self, cx: &App) -> impl IntoElement {
        v_flex()
            .w(rems(46.))
            .max_w_full()
            .min_w_0()
            .gap_0p5()
            .child(self.clone())
            .child(self.info.line("menu-ddc", cx).pl(rems(0.875)))
    }
}

impl ScreenInfo {
    fn line(&self, badge_id: &'static str, cx: &App) -> Div {
        let ddc = self.ddc == Some(true);
        let badge = h_flex()
            .id(badge_id)
            .flex_shrink_0()
            .gap_1()
            .text_xs()
            .text_color(if ddc { rgb(0xffffff) } else { rgb(0x555555) })
            .when(!cx.theme().is_dark() && ddc, |e| {
                e.bg(rgb(0x565656)).px_1().rounded_sm()
            })
            .child(Icon::new(gpui_kit::assets::IconName::Cpu).size(rems(0.875)))
            .child("DDC")
            .test_support();
        h_flex()
            .gap_1()
            .child(hint(self.detail.clone(), cx).min_w_0())
            .child(badge)
    }
}

fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .line_height(rems(1.125))
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

fn short_status(status: &str) -> &str {
    match status {
        "正在降低目标屏幕亮度…" => "正在降低亮度…",
        "正在恢复目标屏幕亮度…" => "正在恢复亮度…",
        "目标屏幕已调至最低亮度" => "已调至最低亮度",
        "目标屏幕亮度已恢复" => "亮度已恢复",
        _ => status,
    }
}

fn row(label: &'static str, detail: Option<Div>, control: impl IntoElement, stack: bool) -> Div {
    div()
        .flex()
        .when(!stack, |e| e.items_center().gap_4())
        .when(stack, |e| e.flex_col().gap_2())
        .min_h(rems(3.5))
        .py_3()
        .justify_between()
        .child(
            v_flex()
                .min_w_0()
                .gap_1()
                .when(!stack, |e| e.flex_1())
                .child(div().font_weight(FontWeight::MEDIUM).child(label))
                .children(detail),
        )
        .child(control)
}

fn section_title(icon: IconName, title: &'static str, cx: &App) -> Div {
    h_flex()
        .gap_2()
        .pl_1()
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(icon).small())
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
}

fn rows_with_dividers(rows: Vec<Div>, cx: &App) -> Div {
    v_flex().children(
        rows.into_iter()
            .enumerate()
            .map(|(ix, row)| row.when(ix != 0, |e| e.border_t_1().border_color(cx.theme().border))),
    )
}

fn card(rows: Vec<Div>, cx: &App) -> Div {
    rows_with_dividers(rows, cx)
        .px_4()
        .bg(cx.theme().group_box)
        .rounded(cx.theme().radius_lg)
}

fn section(icon: IconName, title: &'static str, rows: Vec<Div>, cx: &App) -> Div {
    v_flex()
        .gap_2()
        .flex_shrink_0()
        .child(section_title(icon, title, cx))
        .child(card(rows, cx))
}

impl Settings {
    fn header(&self, cx: &Context<Self>) -> Div {
        h_flex()
            .flex_shrink_0()
            .gap_3()
            .py_5()
            .child(img(self.logo.clone()).size_12().flex_shrink_0())
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .items_end()
                    .child(
                        div()
                            .text_size(rems(1.75))
                            .line_height(rems(1.75))
                            .font_weight(FontWeight::BOLD)
                            .child("fishcreen"),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .h(rems(1.125))
                            .gap_1()
                            .child(
                                Button::new("check-release")
                                    .ghost()
                                    .xsmall()
                                    .min_w(rems(2.5))
                                    .when(!self.checking_release, |button| {
                                        button.label(env!("CARGO_PKG_VERSION"))
                                    })
                                    .text_color(cx.theme().muted_foreground)
                                    .accessibility_label(if self.checking_release {
                                        "正在检查更新"
                                    } else {
                                        concat!("检查更新，当前版本 ", env!("CARGO_PKG_VERSION"))
                                    })
                                    .tooltip("检查 GitHub 更新")
                                    .loading(self.checking_release)
                                    .disabled(self.checking_release)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.check_release(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("github")
                                    .icon(IconName::Github)
                                    .small()
                                    .ghost()
                                    .accessibility_label("打开 fishcreen 的 GitHub 项目主页")
                                    .tooltip("在 GitHub 查看 fishcreen")
                                    .on_click(|_, _, cx| {
                                        cx.open_url("https://github.com/tori-RR/fishcreen")
                                    }),
                            ),
                    ),
            )
            .child(
                Button::new("restore")
                    .ghost()
                    .icon(IconName::Undo2)
                    .label("立即恢复")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.run(Operation::Restore, false, window, cx)
                    })),
            )
    }

    fn screens(&self, draft: &AppSettings, width: Rems, cx: &Context<Self>) -> Div {
        let info = ScreenInfo::new(self.selected_monitor());
        let mut rows = vec![row(
            "选择屏幕",
            None,
            h_flex()
                .flex_shrink_0()
                .gap_2()
                .child(
                    Switch::new("screen-enabled")
                        .accessibility_label("启用当前屏幕")
                        .checked(draft.enabled)
                        .disabled(self.busy)
                        .on_change(cx.listener(|this, checked, _, cx| {
                            this.edits.screen.enabled =
                                (*checked != this.snapshot.settings.enabled).then_some(*checked);
                            this.changed(cx);
                        })),
                )
                .child(
                    div().w(width).child(
                        Select::new(&self.monitor)
                            .id("monitor")
                            .accessibility_label("选择屏幕")
                            .menu_width(SELECT_WIDTH)
                            .w_full()
                            .disabled(self.busy || self.preset_edit.is_some()),
                    ),
                )
                .child(
                    Button::new("refresh-ddc")
                        .icon(IconName::RotateCw)
                        .accessibility_label("刷新屏幕并检测 DDC")
                        .tooltip("刷新屏幕并检测 DDC")
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.changed(cx);
                            if this.sender.try_send(Event::ProbeDdc).is_ok() {
                                this.show_feedback("已请求检测 DDC", cx);
                            } else {
                                this.error = Some("调光核心未响应".into());
                            }
                        })),
                ),
            false,
        )];
        if let Some(model) = &self.snapshot.recovery_requires_confirmation {
            rows.push(row(
                "旧版亮度记录",
                Some(hint(
                    format!("请选择之前被调暗的 {model} 原屏幕，再确认恢复。"),
                    cx,
                )),
                Button::new("confirm-recovery")
                    .label("确认原屏幕并恢复…")
                    .disabled(
                        self.busy
                            || !self
                                .snapshot
                                .monitors
                                .iter()
                                .any(|m| m.stable_id == draft.target_stable_id),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
                true,
            ));
        }
        let naming = self.preset_edit.is_some();
        let field = if naming {
            Input::new(&self.preset_name)
                .id("preset-name")
                .aria_label("预设名称")
                .w_full()
                .disabled(self.busy)
                .into_any_element()
        } else {
            Select::new(&self.mode)
                .id("mode")
                .accessibility_label("运行模式")
                .w_full()
                .disabled(self.busy)
                .into_any_element()
        };
        let action = if naming {
            Button::new("save-preset")
                .icon(gpui_kit::assets::IconName::Check)
                .accessibility_label("保存预设")
                .tooltip("保存预设 · Enter")
                .on_click(cx.listener(|this, _, window, cx| this.save_preset(window, cx)))
        } else {
            Button::new("add-preset")
                .icon(IconName::Plus)
                .accessibility_label("添加预设")
                .tooltip("将当前模式保存为预设")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.edit_preset(PresetEdit::Create, window, cx)
                }))
        };
        rows.push(
            h_flex()
                .min_h(rems(3.5))
                .py_3()
                .justify_between()
                .gap_2()
                .child(
                    info.line("selected-ddc", cx)
                        .flex_1()
                        .min_w_0()
                        .flex_wrap()
                        .id("screen-info")
                        .aria_label(info.detail.clone())
                        .test_support(),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_2()
                        .when_some(draft.selected_preset.filter(|_| !naming), |e, id| {
                            let button = if self.edits.preset_profiles.contains_key(&id)
                                || self.numbers.iter().any(|n| n.pending)
                            {
                                Button::new("update-preset")
                                    .icon(gpui_kit::assets::IconName::Save)
                                    .accessibility_label("保存预设修改")
                                    .tooltip("保存到当前预设，所有使用它的屏幕都会更新")
                                    .disabled(self.busy)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.update_preset(id, window, cx)
                                    }))
                            } else if self
                                .preset_saved
                                .as_ref()
                                .is_some_and(|(saved, _)| *saved == id)
                            {
                                Button::new("preset-saved")
                                    .icon(gpui_kit::assets::IconName::SaveCheck)
                                    .accessibility_label("预设已保存")
                                    .tooltip("预设已保存")
                                    .disabled(true)
                            } else {
                                Button::new("rename-preset")
                                    .icon(gpui_kit::assets::IconName::PencilLine)
                                    .accessibility_label("重命名预设")
                                    .tooltip("重命名预设")
                                    .disabled(self.busy)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.edit_preset(PresetEdit::Rename(id), window, cx)
                                    }))
                            };
                            e.child(button)
                        })
                        .child(div().w(width).child(field))
                        .child(action.disabled(self.busy)),
                ),
        );
        section(IconName::PanelRight, "屏幕与模式", rows, cx)
    }

    fn footer(&self, compact: bool, cx: &Context<Self>) -> Div {
        let dirty = self.dirty();
        let settings = &self.snapshot.settings;
        let id = &settings.target_stable_id;
        let connected = self
            .snapshot
            .monitors
            .iter()
            .any(|m| m.stable_id.eq_ignore_ascii_case(id));
        let active = connected && settings.active_screen(id).is_some();
        let status = if !connected {
            "此屏幕未连接"
        } else if !active {
            "此屏幕已停用"
        } else {
            short_status(
                self.snapshot
                    .screen_status
                    .get(id)
                    .unwrap_or(&self.snapshot.status),
            )
        };
        let notice = if self.busy {
            Some("处理中…")
        } else if dirty {
            Some("有未应用的修改")
        } else {
            self.feedback.as_ref().map(|(message, _)| *message)
        };
        let w = if compact { rems(3.875) } else { rems(4.75) };
        v_flex()
            .flex_shrink_0()
            .py_4()
            .gap_2()
            .when_some(self.error.as_ref(), |e, error| {
                e.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(error.clone()),
                )
            })
            .when_some(
                self.feedback.as_ref().filter(|_| dirty),
                |e, (message, _)| e.child(hint(*message, cx)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .id("live-status")
                                    .role(Role::Status)
                                    .aria_label(status.to_owned())
                                    .child(status_dot(active, cx))
                                    .child(hint(status.to_owned(), cx).min_w_0())
                                    .test_support(),
                            )
                            .when_some(notice, |e, message| {
                                e.child(
                                    hint(message, cx)
                                        .id("save-status")
                                        .role(Role::Status)
                                        .test_support(),
                                )
                            }),
                    )
                    .child(
                        Button::new("cancel")
                            .secondary()
                            .label("取消")
                            .tooltip("撤销所有屏幕尚未应用的修改")
                            .w(w)
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
                    )
                    .child(
                        Button::new("apply")
                            .secondary()
                            .label("应用")
                            .tooltip("应用并保持窗口打开  Ctrl+S")
                            .w(w)
                            .disabled(self.busy || !dirty || self.preset_edit.is_some())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.apply(false, window, cx)),
                            ),
                    )
                    .child(
                        Button::new("save")
                            .primary()
                            .label("保存")
                            .w(w)
                            .disabled(self.busy || self.preset_edit.is_some())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.apply(true, window, cx)),
                            ),
                    ),
            )
    }

    fn whitelist(&self, paths: &[String], cx: &Context<Self>) -> Div {
        let disabled = self.busy || self.loading_processes;
        v_flex()
            .gap_2()
            .pb_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Select::new(&self.processes)
                                .id("process-picker")
                                .accessibility_label("从当前进程添加应用")
                                .placeholder(if self.loading_processes {
                                    "正在读取进程…"
                                } else {
                                    "从当前进程添加应用"
                                })
                                .search_placeholder("搜索进程名或 PID")
                                .w_full()
                                .disabled(disabled),
                        ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .capture_any_mouse_down(cx.listener(Self::start_window_pick))
                            .child(
                                Button::new("pick-window")
                                    .icon(gpui_kit::assets::IconName::Crosshair)
                                    .accessibility_label("拾取窗口添加应用")
                                    .tooltip(
                                        "按住准星拖到目标窗口，松开添加到白名单\nEsc 或右键取消",
                                    )
                                    .disabled(self.busy),
                            ),
                    )
                    .child(
                        Button::new("refresh-processes")
                            .icon(IconName::RotateCw)
                            .accessibility_label("刷新进程列表")
                            .tooltip("刷新进程列表")
                            .disabled(disabled)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.refresh_processes(window, cx)
                            })),
                    ),
            )
            .children(paths.iter().enumerate().map(|(index, path)| {
                let name = app_name(path).to_owned();
                let remove_path = path.clone();
                let path = path.clone();
                h_flex()
                    .gap_2()
                    .pl_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .id(("app-path", index))
                            .tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
                            .child(name.clone()),
                    )
                    .child(
                        Button::new(("remove-app", index))
                            .ghost()
                            .small()
                            .label("移除")
                            .accessibility_label(format!("移除 {name}"))
                            .disabled(self.busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let mut paths = this.draft().screen.app_whitelist;
                                paths.retain(|entry| entry != &remove_path);
                                this.set_whitelist(paths, cx);
                            })),
                    )
            }))
    }

    fn content(&self, compact: bool, cx: &Context<Self>) -> Div {
        let draft = self.draft();
        let p = Self::profile(&draft);
        let ddc = self.ddc_available();
        let hardware = ddc && draft.hardware_dimming_enabled;
        let width = if compact { rems(10.75) } else { SELECT_WIDTH };
        let segments = |id: &'static str,
                        labels: [&'static str; 2],
                        second: bool,
                        choose: fn(&mut Profile, bool)| {
            let tabs = TabBar::new((id, 0usize))
                .segmented()
                .w_full()
                .selected_index(usize::from(second))
                .children(labels.map(|label| {
                    Tab::new()
                        .label(label)
                        .flex_1()
                        .justify_center()
                        .disabled(self.busy)
                }))
                .on_click(cx.listener(move |this, index: &usize, window, cx| {
                    if second != (*index == 1) && !this.busy {
                        let mut profile = Self::profile(&this.draft());
                        choose(&mut profile, *index == 1);
                        this.change_appearance(profile, window, cx);
                    }
                }));
            div()
                .id(id)
                .w(width)
                .flex_shrink_0()
                .child(tabs)
                .test_support()
        };
        let number = |field: Field| {
            let n = &self.numbers[field as usize];
            let spec = n.spec;
            let enabled = spec.enabled(&p, hardware, draft.idle_blackout_enabled);
            let disabled = self.busy || !enabled;
            row(
                spec.label,
                None,
                h_flex()
                    .flex_shrink_0()
                    .gap_3()
                    .when(!compact, |e| e.w(width))
                    .child(
                        div().flex_1().min_w_0().px_2().child(
                            Slider::new(&n.slider)
                                .accessibility_label(spec.label)
                                .disabled(disabled),
                        ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                div().w(rems(3.5)).flex_shrink_0().child(
                                    Input::new(&n.input)
                                        .id(spec.id)
                                        .aria_label(format!("{}数值", spec.label))
                                        .w_full()
                                        .disabled(disabled),
                                ),
                            )
                            .child(hint(spec.unit, cx).w_4()),
                    ),
                compact,
            )
            .when(!enabled, |e| e.opacity(0.65))
        };
        let toggle =
            |id: &'static str,
             label: &'static str,
             value: bool,
             locked: bool,
             update: fn(&mut Self, bool, &mut Window, &mut Context<Self>)| {
                row(
                    label,
                    None,
                    Switch::new(id)
                        .accessibility_label(label)
                        .checked(value)
                        .disabled(self.busy || locked)
                        .on_change(cx.listener(move |this, checked, window, cx| {
                            update(this, *checked, window, cx)
                        })),
                    false,
                )
            };
        let blackout_group = v_flex().gap_2().flex_shrink_0().child(
            h_flex()
                .justify_between()
                .pr_4()
                .child(section_title(IconName::Moon, "空闲熄屏", cx))
                .child(
                    Switch::new("idle-blackout")
                        .accessibility_label("空闲熄屏")
                        .checked(draft.idle_blackout_enabled)
                        .disabled(self.busy)
                        .on_change(cx.listener(|this, checked: &bool, window, cx| {
                            if !*checked {
                                this.blackout_preview = None;
                                this.window_pick = None;
                            }
                            this.edits.screen.idle_blackout = (*checked
                                != this.snapshot.settings.idle_blackout_enabled)
                                .then_some(*checked);
                            this.sync(window, cx);
                        })),
                ),
        );
        v_flex()
            .gap_6()
            .pb_5()
            .child(self.screens(&draft, width, cx))
            .child(
                v_flex()
                    .gap_2()
                    .flex_shrink_0()
                    .when(!ddc, |group| group.opacity(0.6))
                    .child(
                        h_flex()
                            .justify_between()
                            .pr_4()
                            .child(section_title(IconName::Sun, "硬件调光", cx))
                            .child(
                                Switch::new("hardware-dimming")
                                    .accessibility_label("硬件调光")
                                    .checked(hardware)
                                    .disabled(self.busy || !ddc)
                                    .on_change(cx.listener(|this, checked, window, cx| {
                                        if !this.ddc_available() {
                                            return;
                                        }
                                        this.edits.screen.hardware_dimming = (*checked
                                            != this.snapshot.settings.hardware_dimming_enabled)
                                            .then_some(*checked);
                                        this.sync(window, cx);
                                    })),
                            ),
                    )
                    .when(hardware || !ddc, |group| {
                        let arrow = if self.advanced {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        };
                        let advanced = Button::new("advanced")
                            .ghost()
                            .w_full()
                            .px_0()
                            .accessibility_label(if self.advanced {
                                "收起高级选项"
                            } else {
                                "展开高级选项"
                            })
                            .disabled(self.busy || !ddc)
                            .child(
                                h_flex()
                                    .w_full()
                                    .justify_between()
                                    .child("高级")
                                    .child(Icon::new(arrow).small()),
                            )
                            .on_click(
                                cx.listener(|this, _, window, cx| this.toggle_advanced(window, cx)),
                            );
                        let mut rows = vec![
                            number(Field::Leave),
                            number(Field::Restore),
                            toggle(
                                "fade-enabled",
                                "亮度渐变",
                                hardware && p.brightness_fade_enabled,
                                !ddc,
                                |this, v, window, cx| {
                                    let mut profile = Self::profile(&this.draft());
                                    profile.brightness_fade_enabled = v;
                                    this.edit_profile(profile, window, cx);
                                },
                            ),
                            div().py_2().child(advanced),
                        ];
                        if self.advanced {
                            rows.extend([
                                number(Field::Fade),
                                number(Field::FadeFrames),
                                number(Field::Exponent),
                                number(Field::RestoreFrames),
                            ]);
                        }
                        let note = hint(if ddc {
                            "硬件亮度通过 DDC 控制。帧数较高时，显示器响应可能延长实际过渡时间。"
                        } else {
                            "DDC 亮度控制不可用，可刷新屏幕重新检测。"
                        }, cx);
                        group.child(card(rows, cx)).child(note.px_1())
                    }),
            )
            .child(blackout_group.when(draft.idle_blackout_enabled, |group| {
                let mut rows = vec![
                    number(Field::Idle),
                    toggle(
                        "blackout-on-leave",
                        "失焦生效",
                        p.blackout_on_leave,
                        false,
                        |this, enabled, window, cx| {
                            if !enabled {
                                // The input's blur event may still be queued when the row disappears.
                                this.capture_number_edits(cx);
                                if !this.commit_number(
                                    &FIELDS[Field::BlackoutLeaveDelay as usize],
                                    window,
                                    cx,
                                ) {
                                    return;
                                }
                            }
                            let mut profile = Self::profile(&this.draft());
                            profile.blackout_on_leave = enabled;
                            this.edit_profile(profile, window, cx);
                        },
                    ),
                ];
                if p.blackout_on_leave {
                    rows.push(number(Field::BlackoutLeaveDelay));
                }
                rows.extend([
                    number(Field::Uncover),
                    row(
                        "熄屏样式",
                        None,
                        h_flex()
                            .flex_shrink_0()
                            .gap_2()
                            .child(
                                Button::new("preview-blackout")
                                    .w(rems(3.25))
                                    .secondary()
                                    .label(if self.blackout_preview.is_some() {
                                        "停止"
                                    } else {
                                        "预览"
                                    })
                                    .accessibility_label(if self.blackout_preview.is_some() {
                                        "停止预览"
                                    } else {
                                        "预览熄屏效果"
                                    })
                                    .tooltip(if self.blackout_preview.is_some() {
                                        "停止预览 · Esc"
                                    } else {
                                        "在当前选择的屏幕上预览一次"
                                    })
                                    .disabled(self.busy || self.window_pick.is_some())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_preview(window, cx)
                                    })),
                            )
                            .child(segments("blackout-style", ["黑屏", "百叶窗"], p.blackout_style.has_slats(), |profile, blinds| {
                                if blinds {
                                    profile.blackout_style = BlackoutStyle::Blinds;
                                } else {
                                    profile.set_blackout_fade(profile.blackout_fade_milliseconds);
                                }
                            })),
                        false,
                    ),
                ]);
                if p.blackout_style.has_slats() {
                    let angle = self.dial_angle(p.slat_perspective);
                    rows.push(row("叶片风格", None, h_flex()
                        .gap_3().justify_between().flex_shrink_0()
                        .child(slat_sketch(angle))
                        .child(segments("slat-style", ["垂直", "立体"], angle > 0, Profile::enable_slat_perspective)), compact));
                    let degrees = format!("{angle}°");
                    rows.push(row("视角", None, h_flex()
                        .gap_3().justify_between().flex_shrink_0()
                        .child(div().id("slat-degrees")
                            .w(rems(2.5)).text_right()
                            .aria_label(degrees.clone())
                            .child(degrees)
                            .test_support())
                        .child(self.slat_dial(width, cx)), compact));
                    rows.push(number(Field::SlatCount));
                    rows.push(number(Field::SlatClose));
                    rows.push(number(Field::SlatBrightness));
                    rows.push(number(Field::SlatTargetBrightness));
                } else {
                    rows.push(row(
                        "黑屏方式",
                        None,
                        segments("blackout-kind", ["直接黑屏", "渐变黑屏"], p.blackout_style == BlackoutStyle::Fade, Profile::enable_blackout_fade),
                        false,
                    ));
                    rows.push(number(Field::BlackoutFade));
                }
                rows.extend([
                    toggle(
                        "active",
                        "显示活跃应用",
                        draft.show_active_window,
                        false,
                        |this, v, _, cx| {
                            this.edits.screen.active =
                                (v != this.snapshot.settings.show_active_window).then_some(v);
                            this.changed(cx);
                        },
                    ),
                    v_flex()
                        .child(toggle(
                            "whitelist-enabled",
                            "显示指定应用",
                            draft.show_whitelisted_apps,
                            false,
                            |this, enabled, window, cx| {
                                this.edits.screen.show_whitelisted_apps = (enabled
                                    != this.snapshot.settings.show_whitelisted_apps)
                                    .then_some(enabled);
                                if enabled {
                                    this.refresh_processes(window, cx);
                                }
                                this.changed(cx);
                            },
                        ))
                        .when(draft.show_whitelisted_apps, |e| {
                            e.child(self.whitelist(&draft.app_whitelist, cx))
                        }),
                ]);
                group.child(card(rows, cx))
            }))
            .child(section(
                IconName::Settings2,
                "常规",
                vec![
                    row(
                        "界面外观",
                        None,
                        div().w(width).flex_shrink_0().child(
                            Select::new(&self.appearance)
                                .id("theme")
                                .accessibility_label("界面外观")
                                .w_full()
                                .disabled(self.busy),
                        ),
                        false,
                    ),
                    row(
                        "配置文件",
                        None,
                        Button::new("open-config")
                            .secondary()
                            .label("打开配置目录")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let dir = crate::config::data_dir();
                                if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| {
                                    std::process::Command::new("explorer.exe").arg(dir).spawn()
                                }) {
                                    this.error = Some(format!("打开配置目录失败：{e}"));
                                    cx.notify();
                                }
                            })),
                        false,
                    ),
                    toggle(
                        "startup",
                        "开机启动",
                        self.edits.startup.unwrap_or(self.startup),
                        false,
                        |this, v, _, cx| {
                            this.edits.startup = Some(v);
                            this.changed(cx);
                        },
                    ),
                ],
                cx,
            ))
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = window.viewport_size().width < window.rem_size() * 32.;
        let column = || {
            div()
                // Keep the scroll area's line step independent of the smaller label font.
                .text_sm()
                .w_full()
                .max_w(rems(46.))
                .mx_auto()
                .when(compact, |e| e.px_4())
                .when(!compact, |e| e.px_6())
        };
        v_flex()
            .id("settings")
            .key_context("Fishcreen")
            .track_focus(&self.focus)
            .tab_group()
            .when(self.dial.is_some(), |el| {
                el.on_mouse_move(cx.listener(Self::move_dial))
            })
            .capture_any_mouse_up(cx.listener(Self::release_dial))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release_dial))
            .capture_any_mouse_up(cx.listener(Self::finish_window_pick))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_window_pick))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape"
                    && (this.dial.take().is_some()
                        || this.blackout_preview.take().is_some()
                        || this.window_pick.take().is_some()
                        || (!this.busy && this.preset_edit.take().is_some()))
                {
                    this.changed(cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &Apply, window, cx| this.apply(false, window, cx)))
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(column().flex_shrink_0().child(self.header(cx)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("settings-scroll")
                            .size_full()
                            .track_scroll(&self.scroll.handle)
                            .overflow_y_scroll()
                            .lock_scroll_axis()
                            .child(
                                div()
                                    .min_h_full()
                                    .on_scroll(cx.listener(Self::scroll_settings))
                                    .child(column().child(self.content(compact, cx))),
                            ),
                    )
                    .vertical_scrollbar(&self.scroll.handle),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(column().child(self.footer(compact, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::short_status;

    #[test]
    fn footer_shortens_brightness_updates_and_keeps_other_messages() {
        for (status, display) in [
            ("正在降低目标屏幕亮度…", "正在降低亮度…"),
            ("目标屏幕已调至最低亮度", "已调至最低亮度"),
            ("正在恢复目标屏幕亮度…", "正在恢复亮度…"),
            ("目标屏幕亮度已恢复", "亮度已恢复"),
            (
                "未找到已选择的屏幕，已暂停自动暗屏",
                "未找到已选择的屏幕，已暂停自动暗屏",
            ),
        ] {
            assert_eq!(short_status(status), display);
        }
    }
}
