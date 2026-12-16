use super::*;
use gpui_kit::component::checkbox::Checkbox;
fn row() -> Div {
    div().h_flex().flex_wrap().gap_2().items_center()
}
impl Dashboard {
    pub(in crate::vault_view) fn generator_popup(
        &self,
        g: &Generator,
        cx: &mut Context<Self>,
    ) -> Div {
        let words = g.config.words;
        let tabs = self.mode_tabs(words, cx);
        let options = if words {
            self.word_options(g, cx)
        } else {
            self.character_options(g, cx)
        };
        let body = div()
            .v_flex()
            .gap_3()
            .p_4()
            .child(self.generated_preview(g, cx))
            .child(self.number_control(g, cx))
            .child(options);
        let dialog = div()
            .v_flex()
            .w_full()
            .max_w(px(470.))
            .h(px(480.))
            .max_h_full()
            .rounded_xl()
            .overflow_hidden()
            .bg(self.color(0xffffff))
            .border_1()
            .border_color(self.color(0xd3d8df))
            .shadow_lg()
            .child(
                row()
                    .flex_shrink_0()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(self.color(0xd3d8df))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Password generator"),
                    )
                    .child(
                        Button::new("generator-close")
                            .icon(workspace::catalog(gpui_kit::assets::IconName::X))
                            .ghost()
                            .small()
                            .tooltip("Cancel")
                            .on_click(cx.listener(|s, _, w, cx| s.dismiss_generator(false, w, cx))),
                    ),
            )
            .child(div().flex_shrink_0().px_4().pt_4().child(tabs))
            .child(
                div()
                    .id(("generator-scroll", words as usize))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                row()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(self.color(0xd3d8df))
                    .p_3()
                    .child(
                        button(
                            "generator-use",
                            if words {
                                "Use this passphrase"
                            } else {
                                "Use this password"
                            },
                        )
                        .primary()
                        .w_full()
                        .disabled(g.value.is_err())
                        .on_click(cx.listener(|s, _, w, cx| s.dismiss_generator(true, w, cx))),
                    ),
            );
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p_2()
            .bg(rgba(0x00000080))
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    s.dismiss_generator(false, w, cx);
                    cx.stop_propagation();
                }
            }))
            .child(dialog)
    }
    fn mode_tabs(&self, words: bool, cx: &mut Context<Self>) -> Div {
        let mut tabs = row().p_1().rounded_lg().bg(self.color(0xf1f3f6));
        for (label, mode) in [("Password", false), ("Passphrase", true)] {
            tabs = tabs.child(
                button(label, label)
                    .flex_1()
                    .ghost()
                    .when(mode == words, |b| b.bg(self.color(0xdce2ea)))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if let Some(g) = &mut s.vault.generator
                            && g.config.words != mode
                        {
                            g.config.words = mode;
                            g.length.update(cx, |i, cx| {
                                i.set_value(if mode { "8" } else { "14" }, w, cx)
                            });
                            g.refresh(cx);
                            s.touch_vault();
                            cx.notify();
                        }
                    })),
            );
        }
        tabs
    }
    fn character_color(&self, c: char) -> u32 {
        if c.is_ascii_digit() {
            if self.dark { 0x88bcff } else { 0x1754ab }
        } else if c.is_ascii_punctuation() {
            if self.dark { 0xffac7c } else { 0x9b3900 }
        } else {
            INK
        }
    }
    fn generated_preview(&self, g: &Generator, cx: &mut Context<Self>) -> Div {
        let mut preview = div()
            .h_flex()
            .items_center()
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(self.color(0xd3d8df));
        let mut value = div().flex_1().min_w_0().h_flex().flex_wrap();
        match &g.value {
            Ok(text) => {
                for c in text.chars() {
                    let color = self.character_color(c);
                    value = value.child(
                        div()
                            .font_family("monospace")
                            .text_color(self.color(color))
                            .child(if c == ' ' {
                                "\u{a0}".to_string()
                            } else {
                                c.to_string()
                            }),
                    );
                }
            }
            Err(msg) => value = value.child(self.caption(*msg)),
        }
        preview = preview.child(value).child(
            Button::new("refresh-password")
                .small()
                .ghost()
                .icon(IconName::RefreshCw)
                .tooltip("Regenerate")
                .on_click(cx.listener(|s, _, _, cx| s.configure(cx, |_| {}))),
        );
        preview.child(
            Button::new("copy-generated")
                .small()
                .ghost()
                .disabled(g.value.is_err())
                .icon(if g.copied {
                    IconName::Check
                } else {
                    IconName::Copy
                })
                .tooltip("Copy")
                .on_click(cx.listener(|s, _, _, cx| s.copy_generated(cx))),
        )
    }
    fn number_control(&self, g: &Generator, cx: &mut Context<Self>) -> Div {
        let (label, min, max) = if g.config.words {
            ("Words", 3, 24)
        } else {
            ("Length", 5, 128)
        };
        let mut line = row().child(div().flex_1().child(label));
        for (key, step, icon) in [
            ("shorter", -1, IconName::Minus),
            ("longer", 1, IconName::Plus),
        ] {
            if step > 0 {
                line = line.child(div().w(px(62.)).child(Input::new(&g.length).small()));
            }
            line = line.child(Button::new(key).small().icon(icon).on_click(cx.listener(
                move |s, _, w, cx| {
                    if let Some(g) = &mut s.vault.generator {
                        let n = g.length.read(cx).value().parse::<i32>().unwrap_or(min);
                        g.length.update(cx, |v, cx| {
                            v.set_value((n + step).clamp(min, max).to_string(), w, cx)
                        });
                        g.refresh(cx);
                        s.touch_vault();
                        cx.notify();
                    }
                },
            )));
        }
        div()
            .v_flex()
            .gap_1()
            .child(line)
            .child(self.caption(if g.config.words {
                "3–24 words. Use 8 or more for a strong passphrase."
            } else {
                "5–128 characters. Use 14 or more for a strong password."
            }))
    }
    fn character_options(&self, g: &Generator, cx: &mut Context<Self>) -> Div {
        let mut choices = row().gap_3();
        for (i, label) in ["A–Z", "a–z", "0–9", "!@#$%^&*"].into_iter().enumerate() {
            choices = choices.child(
                Checkbox::new(("class", i))
                    .checked(g.config.classes[i])
                    .label(label)
                    .on_click(
                        cx.listener(move |s, yes, _, cx| s.configure(cx, |o| o.classes[i] = *yes)),
                    ),
            );
        }
        let mut minima = row().gap_3();
        for (i, label) in ["Minimum numbers", "Minimum special"]
            .into_iter()
            .enumerate()
        {
            let controls = self.minimum_control(g, i, cx);
            minima = minima.child(
                div()
                    .v_flex()
                    .flex_1()
                    .gap_1()
                    .child(self.caption(label))
                    .child(controls),
            );
        }
        div()
            .v_flex()
            .gap_3()
            .child("Include")
            .child(choices)
            .child(minima)
            .child(
                Checkbox::new("avoid-similar")
                    .label("Avoid ambiguous characters")
                    .checked(g.config.avoid_similar)
                    .on_click(
                        cx.listener(|s, yes, _, cx| s.configure(cx, |o| o.avoid_similar = *yes)),
                    ),
            )
    }
    fn minimum_control(&self, g: &Generator, i: usize, cx: &mut Context<Self>) -> Div {
        let active = g.config.classes[i + 2];
        let n = g.config.min[i];
        let shown = if active { n } else { 0 };
        let mut controls = row();
        for (name, up, icon) in [
            ("less", false, IconName::Minus),
            ("more", true, IconName::Plus),
        ] {
            if up {
                controls = controls.child(div().w(px(30.)).text_center().child(shown.to_string()));
            }
            controls = controls.child(
                Button::new((name, i))
                    .icon(icon)
                    .small()
                    .disabled(!active || if up { n >= 128 } else { n == 0 })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.configure(cx, |o| {
                            o.min[i] = if up { n + 1 } else { n.saturating_sub(1) }
                        })
                    })),
            );
        }
        controls
    }
    fn word_options(&self, g: &Generator, cx: &mut Context<Self>) -> Div {
        let mut separators = row();
        for (i, label) in ["Hyphen", "Space", "Period", "Underscore"]
            .into_iter()
            .enumerate()
        {
            separators = separators.child(
                button(label, label)
                    .small()
                    .ghost()
                    .when(g.config.separator == i, |b| b.bg(self.color(0xdce2ea)))
                    .on_click(cx.listener(move |s, _, _, cx| s.configure(cx, |o| o.separator = i))),
            );
        }
        div()
            .v_flex()
            .gap_3()
            .child("Separator")
            .child(separators)
            .child(
                Checkbox::new("capital")
                    .label("Capitalize words")
                    .checked(g.config.capitalize)
                    .on_click(
                        cx.listener(|s, yes, _, cx| s.configure(cx, |o| o.capitalize = *yes)),
                    ),
            )
            .child(
                Checkbox::new("number")
                    .label("Include a number")
                    .checked(g.config.number)
                    .on_click(cx.listener(|s, yes, _, cx| s.configure(cx, |o| o.number = *yes))),
            )
    }
}
