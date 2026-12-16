use super::*;

#[derive(Default, Copy, Clone, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Exposed,
    Reused,
    Weak,
    History,
}

impl Filter {
    fn matches(self, c: &Check) -> bool {
        match self {
            Self::All => c.exposed || c.reused || c.weak,
            Self::Exposed => c.exposed,
            Self::Reused => c.reused,
            Self::Weak => c.weak,
            Self::History => false,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::All => "All issues",
            Self::Exposed => "Exposed",
            Self::Reused => "Reused",
            Self::Weak => "Weak",
            Self::History => "History",
        }
    }
    fn icon(self) -> IconName {
        match self {
            Self::All => IconName::LayoutDashboard,
            Self::Exposed => IconName::CircleAlert,
            Self::Reused => IconName::Copy,
            Self::Weak => IconName::TriangleAlert,
            Self::History => IconName::BookOpen,
        }
    }
    fn color(self, s: &Dashboard) -> Rgba {
        let (light, dark) = match self {
            Self::Exposed => (0xb62536, 0xff858a),
            Self::Weak => (0x905400, 0xf0bc65),
            Self::Reused => (0x425cab, 0x99b6ff),
            _ => return s.color(INK),
        };
        rgb(if s.dark { dark } else { light })
    }
}
impl Dashboard {
    pub(in crate::vault_view) fn health_button(&self, cx: &mut Context<Self>) -> Button {
        let alert = self
            .vault
            .opened
            .as_ref()
            .is_some_and(|v| v.report.checks.iter().any(|c| c.fresh));
        button(
            "health",
            if alert {
                "New exposure"
            } else {
                "Password health"
            },
        )
        .icon(if alert {
            IconName::CircleAlert
        } else {
            IconName::ChartPie
        })
        .on_click(cx.listener(|s, _, _, cx| {
            if let Some(v) = s.vault.opened.as_mut() {
                if v.report.checks.is_empty() {
                    v.report.checks = v.collect_checks(None);
                }
                v.report.filter = Filter::All;
            }
            s.vault.health_open = true;
            s.touch_vault();
            cx.notify();
        }))
    }
    pub(in crate::vault_view) fn health_view(
        &self,
        v: &OpenVault,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let wide = window.viewport_size().width >= px(730.);
        let r = &v.report;
        let mut main = div()
            .v_flex()
            .h_full()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.health_header(r, cx));
        if !wide {
            main = main.child(self.health_filters(r, false, cx));
        }
        main = main
            .child(self.health_results(v, wide, cx))
            .child(self.health_footer(r, cx));
        div()
            .h_flex()
            .size_full()
            .when(wide, |d| d.child(self.health_filters(r, true, cx)))
            .child(main)
    }
    fn health_header(&self, r: &Report, cx: &mut Context<Self>) -> Div {
        let busy = r.cancel.is_some();
        div()
            .h_flex()
            .items_center()
            .flex_wrap()
            .gap_3()
            .px_5()
            .py_4()
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_w(px(195.))
                    .gap_1()
                    .child(self.heading("Password health"))
                    .child(self.caption(scan_status(r))),
            )
            .child(
                Button::new("scan-hibp")
                    .primary()
                    .icon(if r.checked {
                        IconName::RefreshCw
                    } else {
                        IconName::Search
                    })
                    .label(if busy {
                        "Checking…"
                    } else if r.checked {
                        "Check again"
                    } else {
                        "Check for breaches"
                    })
                    .disabled(busy || r.checks.is_empty())
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.touch_vault();
                        s.scan_passwords(cx);
                    })),
            )
    }
    fn health_filters(&self, r: &Report, wide: bool, cx: &mut Context<Self>) -> Div {
        let mut bar = div()
            .gap_1()
            .p_2()
            .bg(self.color(0xf9fafb))
            .border_color(self.color(0xdce0e5))
            .when(wide, |d| d.v_flex().h_full().w(px(202.)).border_r_1())
            .when(!wide, |d| d.h_flex().flex_wrap().items_center())
            .child(
                button("back", "Passwords")
                    .ghost()
                    .small()
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.vault.health_open = false;
                        s.touch_vault();
                        cx.notify();
                    })),
            )
            .when(wide, |d| {
                d.child(
                    self.caption("Review")
                        .px_2()
                        .pt_4()
                        .pb_1()
                        .font_weight(FontWeight::MEDIUM),
                )
            });
        for f in [
            Filter::All,
            Filter::Exposed,
            Filter::Reused,
            Filter::Weak,
            Filter::History,
        ] {
            if f == Filter::History && r.history.data.1.is_empty() {
                continue;
            }
            let count = r.checks.iter().filter(|c| f.matches(c)).count();
            let value = if f == Filter::Exposed && !r.checked {
                "—".into()
            } else {
                count.to_string()
            };
            bar = bar.child(
                div()
                    .id(f.label())
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_2()
                    .text_sm()
                    .rounded_md()
                    .cursor_pointer()
                    .when(r.filter == f, |d| {
                        d.bg(self.color(0xdce2ea)).font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(r.filter != f, |d| d.hover(|d| d.bg(self.color(0xe9eaee))))
                    .when(wide, |d| {
                        d.child(
                            div()
                                .text_color(f.color(self))
                                .child(Icon::new(f.icon()).small()),
                        )
                    })
                    .child(div().when(wide, |d| d.flex_1()).child(f.label()))
                    .when(f != Filter::History, |d| d.child(self.caption(value)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(v) = s.vault.opened.as_mut() {
                            v.report.filter = f;
                        }
                        s.touch_vault();
                        cx.notify();
                    })),
            );
        }
        bar
    }
    fn health_results(&self, v: &OpenVault, wide: bool, cx: &mut Context<Self>) -> Div {
        let r = &v.report;
        let mut list = div()
            .id(("health-list", r.filter as usize))
            .v_flex()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        let history = r.filter == Filter::History;
        let header = div()
            .h_flex()
            .items_center()
            .px_5()
            .py_2()
            .text_sm()
            .bg(self.color(0xf9fafb))
            .text_color(self.color(MUTED))
            .border_y_1()
            .border_color(self.color(0xdce0e5))
            .child(div().flex_1().child(if history {
                "Recent checks on this device"
            } else {
                "Account"
            }))
            .when(!history && wide, |d| {
                d.child(div().w(px(272.)).child("Issues"))
            });
        if history {
            for &(at, total, exposed, weak, reused) in &r.history.data.1 {
                let time = archive::times(&self.db, at as i64)
                    .map(|t| t.0)
                    .unwrap_or_default();
                list=list.child(div().v_flex().gap_1().px_5().py_3().border_b_1().border_color(self.color(0xe9eaee))
                    .child(time).child(self.caption(format!("{total} checked  ·  {exposed} exposed  ·  {reused} reused  ·  {weak} weak"))));
            }
        } else {
            let mut issues: Vec<_> = r.checks.iter().filter(|c| r.filter.matches(c)).collect();
            issues.sort_by_key(|c| (!c.fresh, !c.exposed, !c.reused));
            if issues.is_empty() {
                list = list.child(self.health_empty(r));
            }
            for c in issues {
                list = list.child(self.health_issue(c, &v.rows[c.row], wide, cx));
            }
        }
        div().v_flex().flex_1().min_h_0().child(header).child(list)
    }
    fn health_empty(&self, r: &Report) -> Div {
        div()
            .flex_1()
            .v_flex()
            .items_center()
            .justify_center()
            .p_5()
            .gap_2()
            .child(Icon::new(if r.checked {
                IconName::CircleCheck
            } else {
                IconName::Info
            }))
            .child(self.caption(empty_message(r)))
    }
    fn health_issue(
        &self,
        c: &Check,
        row: &Row,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let i = c.row;
        let mut issues = div()
            .h_flex()
            .items_center()
            .gap_3()
            .flex_wrap()
            .text_sm()
            .when(wide, |d| d.w(px(244.)));
        for f in [Filter::Exposed, Filter::Reused, Filter::Weak]
            .into_iter()
            .filter(|f| f.matches(c))
        {
            let label = if c.fresh && f == Filter::Exposed {
                "New exposure"
            } else {
                f.label()
            };
            issues = issues.child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_1()
                    .text_color(f.color(self))
                    .child(Icon::new(f.icon()).xsmall())
                    .child(label),
            );
        }
        let title = if row.title.is_empty() {
            "Untitled".to_owned()
        } else {
            row.title.clone()
        };
        let name = div()
            .v_flex()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .when(!row.user.is_empty(), |d| {
                d.child(self.caption(row.user.clone()).truncate())
            });
        div()
            .id(("health-entry", i))
            .h_flex()
            .items_center()
            .cursor_pointer()
            .gap_3()
            .px_5()
            .py_2()
            .flex_shrink_0()
            .border_b_1()
            .border_color(self.color(0xe9eaee))
            .hover(|d| d.bg(self.color(0xf1f3f6)))
            .child(self.site_icon(row, 34.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .when(wide, |d| d.h_flex().items_center())
                    .when(!wide, |d| d.v_flex())
                    .child(name)
                    .child(issues),
            )
            .child(Icon::new(IconName::ChevronRight).small())
            .on_click(cx.listener(move |s, _, w, cx| {
                s.edit_login(i, w, cx);
            }))
    }
    fn health_footer(&self, r: &Report, cx: &mut Context<Self>) -> Div {
        let mut bar = div().h_flex().flex_wrap().items_center().gap_2().child(
            Button::new("explain-health")
                .small()
                .ghost()
                .icon(IconName::Info)
                .label(if r.explain {
                    "Hide details"
                } else {
                    "How checks work"
                })
                .on_click(cx.listener(|s, _, _, cx| {
                    if let Some(v) = s.vault.opened.as_mut() {
                        v.report.explain = !v.report.explain;
                    }
                    s.touch_vault();
                    cx.notify();
                })),
        );
        if r.store.is_some() {
            bar = bar.child(
                Button::new("daily-health")
                    .small()
                    .label(if r.history.data.0 {
                        "Turn off daily checks"
                    } else {
                        "Enable daily checks"
                    })
                    .disabled(r.history.error)
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(v) = s.vault.opened.as_mut() {
                            v.report.toggle_daily(&s.db);
                        }
                        s.touch_vault();
                        cx.notify();
                    })),
            );
        }
        div().v_flex().gap_1().px_4().py_2().border_t_1().border_color(self.color(0xdce0e5))
            .when(r.history.error,|d|d.child(self.caption("Encrypted history unavailable. Automatic checks are paused.")))
            .when(r.explain,|d|d.child(self.caption("pVault sends only the first five characters of each password hash to Have I Been Pwned. A match means the password appeared in a leak. It doesn’t identify the affected account. Reuse and weakness checks run locally. Passwords under 15 characters or with very little variation are flagged. Daily checks run only while unlocked.")))
            .child(bar)
    }
}
fn scan_status(r: &Report) -> String {
    let count = r.checks.len();
    if r.cancel.is_some() {
        format!("Checking {count} passwords…")
    } else if count == 0 {
        "No saved passwords".into()
    } else if r.failed {
        "Check incomplete. Try again when connected.".into()
    } else if r.checked {
        format!(
            "{} of {count} passwords found in breach data",
            r.checks.iter().filter(|c| c.exposed).count()
        )
    } else {
        format!("{count} saved passwords · Local checks only")
    }
}

fn empty_message(r: &Report) -> &'static str {
    match r.filter {
        _ if r.checks.is_empty() => "Add a password to start your review.",
        Filter::Exposed if !r.checked => "Run a breach check to look for exposed passwords.",
        Filter::Exposed => "No matches in the breach database.",
        Filter::Reused => "No reused passwords found.",
        Filter::Weak => "No weak passwords found.",
        _ if !r.checked => "No weak or reused passwords. Check for breaches to finish your review.",
        _ => "No issues found in this check.",
    }
}
