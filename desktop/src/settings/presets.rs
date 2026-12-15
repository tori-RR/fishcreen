use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    h_flex, ActiveTheme, Icon, Sizable,
};

pub(super) enum PresetEdit {
    Create,
    Rename(u64),
}

#[derive(Clone)]
pub(super) struct ModeChoice {
    value: (Mode, Option<u64>),
    title: SharedString,
    owner: WeakEntity<Settings>,
}

impl ModeChoice {
    pub(super) fn selection(settings: &AppSettings) -> (Mode, Option<u64>) {
        (settings.mode, settings.selected_preset)
    }

    pub(super) fn items(settings: &AppSettings, cx: &Context<Settings>) -> Vec<Self> {
        let builtins = MODES.into_iter().map(|(mode, _, name)| Self {
            value: (mode, None),
            title: name.into(),
            owner: cx.weak_entity(),
        });
        builtins
            .chain(settings.presets.iter().map(|p| Self {
                value: (p.mode, Some(p.id)),
                title: p.name.clone().into(),
                owner: cx.weak_entity(),
            }))
            .collect()
    }
}

impl SelectItem for ModeChoice {
    type Value = (Mode, Option<u64>);

    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &Self::Value {
        &self.value
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(id) = self.value.1 else {
            return div().child(self.title.clone()).into_any_element();
        };
        let rename = self.owner.clone();
        let delete = self.owner.clone();
        h_flex()
            .w_full()
            .min_w_0()
            .gap_1()
            .child(
                Button::new(("rename-preset", id as usize))
                    .ghost()
                    .xsmall()
                    .icon(IconName::PencilLine)
                    .accessibility_label(format!("重命名预设 {}", self.title))
                    .tooltip("重命名预设")
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let _ = rename.update(cx, |this, cx| {
                            this.edit_preset(PresetEdit::Rename(id), window, cx)
                        });
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.title.clone()),
            )
            .child(
                Button::new(("delete-preset", id as usize))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::X).text_color(cx.theme().danger))
                    .accessibility_label(format!("删除预设 {}", self.title))
                    .tooltip("删除预设")
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let _ = delete.update(cx, |this, cx| {
                            let mut presets = this.snapshot.settings.presets.clone();
                            presets.retain(|p| p.id != id);
                            window.focus(&this.focus, cx);
                            this.run(Operation::Presets(presets), false, window, cx);
                        });
                    }),
            )
            .into_any_element()
    }
}

fn default_name(presets: &[Preset]) -> String {
    (1..)
        .map(|i| format!("自定义 {i}"))
        .find(|name| !presets.iter().any(|p| p.name == *name))
        .unwrap()
}

impl Settings {
    pub(super) fn mode_picker(
        settings: &AppSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<SelectState<Vec<ModeChoice>>>, Subscription) {
        let mode = picker(
            ModeChoice::items(settings, cx),
            &ModeChoice::selection(settings),
            window,
            cx,
        );
        let subscription = cx.subscribe_in(&mode, window, |this, _, event, window, cx| {
            if let SelectEvent::Confirm(Some((mode, preset))) = event {
                this.edits.mode = Some(*mode);
                this.edits.selected_preset = *preset;
                for n in &mut this.numbers {
                    n.pending = false;
                }
                this.sync(window, cx);
            }
        });
        (mode, subscription)
    }

    pub(super) fn edit_preset(
        &mut self,
        edit: PresetEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let presets = &self.snapshot.settings.presets;
        let name = match edit {
            PresetEdit::Create => String::new(),
            PresetEdit::Rename(id) => {
                let Some(p) = presets.iter().find(|p| p.id == id) else {
                    return;
                };
                p.name.clone()
            }
        };
        let placeholder = default_name(presets);
        if matches!(edit, PresetEdit::Rename(_)) {
            // The trigger is unmounted before Select's blur callback can close the popup.
            (self.mode, self.mode_subscription) = Self::mode_picker(&self.draft(), window, cx);
        }
        self.preset_edit = Some(edit);
        self.preset_name.update(cx, |state, cx| {
            state.set_placeholder(placeholder, window, cx);
            state.set_value(name, window, cx);
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        self.changed(cx);
    }

    pub(super) fn save_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let rename = match self.preset_edit {
            None => return,
            Some(PresetEdit::Create) => None,
            Some(PresetEdit::Rename(id)) => Some(id),
        };
        let mut presets = self.snapshot.settings.presets.clone();
        let mut name = self.preset_name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            name = default_name(&presets);
        }
        if MODES.iter().any(|(_, _, label)| *label == name)
            || presets
                .iter()
                .any(|p| Some(p.id) != rename && p.name.eq_ignore_ascii_case(&name))
        {
            self.error = Some("预设名称已存在，请换一个名称".into());
            cx.notify();
            return;
        }
        if let Some(id) = rename {
            let Some(p) = presets.iter_mut().find(|p| p.id == id) else {
                return;
            };
            if p.name == name {
                self.preset_edit = None;
                self.changed(cx);
                return;
            }
            p.name = name;
        } else {
            if !self.validate_numbers(window, cx) {
                return;
            }
            let draft = self.draft();
            let id = (1..)
                .find(|id| !presets.iter().any(|p| p.id == *id))
                .unwrap();
            presets.push(Preset {
                id,
                name,
                mode: draft.mode,
                profile: Self::profile(&draft),
            });
        }
        self.run(Operation::Presets(presets), false, window, cx);
    }
}
