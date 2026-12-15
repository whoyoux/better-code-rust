//! Per-answer details and the active conversation's composer indicators.
use super::*;
use crate::{identity::agent_label, theme::Palette};
use bc_engine::usage::{ContextWindow, Cost, QuotaWindow, UsageUpdate};
use gpui_kit::component::{h_flex, tooltip::Tooltip, v_flex};

pub(super) fn apply(turn: &mut Turn, context: &mut Option<ContextWindow>, update: UsageUpdate) {
    *context = update.context.or(*context);
    turn.usage = update.run;
}

fn compact(count: i64) -> String {
    if count < 1000 {
        return count.to_string();
    }
    let (scale, suffix) = if count >= 1_000_000 {
        (1_000_000., "M")
    } else {
        (1000., "k")
    };
    let n = format!("{:.1}", count as f64 / scale);
    format!("{}{suffix}", n.trim_end_matches(".0").replace('.', ","))
}

fn price(micros: i64, currency: &str) -> String {
    let n = if (1..1000).contains(&micros) {
        "<0,001".into()
    } else {
        format!("{:.3}", micros as f64 / 1_000_000.)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .replace('.', ",")
    };
    match currency {
        "USD" => format!("{n} $"),
        "EUR" => format!("{n} €"),
        _ => format!("{n} {currency}"),
    }
}

/// Agents report list prices even when a subscription pays. Only accounts on
/// a plan have limit windows, so their spend is not shown. It stays stored.
fn shows_spend(limits: Option<&Vec<QuotaWindow>>) -> bool {
    limits.is_none_or(Vec::is_empty)
}

pub(super) fn reported(turn: &Turn, spend: bool) -> bool {
    (spend && turn.usage.cost.is_some()) || turn.usage.tokens.is_some()
}

pub(super) fn reply(turn: &Turn, ix: usize, spend: bool) -> Option<AnyElement> {
    if !reported(turn, spend) {
        return None;
    }
    let mut parts = Vec::new();
    let mut detail = Vec::new();
    if let Some(Cost { micros, currency }) = turn.usage.cost.as_ref().filter(|_| spend) {
        let amount = price(*micros, currency);
        parts.push(amount.clone());
        detail.push(format!("Koszt odpowiedzi  {amount}"));
    }
    if let Some(t) = turn.usage.tokens {
        parts.push(format!("{} tok.", compact(t.total)));
        detail.push(format!(
            "Tokeny  {} wejście · {} wyjście",
            t.input, t.output
        ));
        for (label, amount) in [
            ("Odczyt z pamięci podręcznej", t.cache_read),
            ("Zapis do pamięci podręcznej", t.cache_write),
            ("Rozumowanie", t.thought),
        ] {
            if let Some(n) = amount {
                detail.push(format!("{label}  {n}"));
            }
        }
    }
    Some(hint(
        ("turn-usage", ix),
        format!("·  {}", parts.join("  ·  ")),
        detail,
    ))
}

fn hint(id: impl Into<ElementId>, text: String, lines: Vec<String>) -> AnyElement {
    div()
        .id(id)
        .flex_shrink_0()
        .child(text)
        .tooltip(move |window, cx| {
            let lines = lines.clone();
            Tooltip::element(move |_, _| {
                v_flex()
                    .gap_1()
                    .children(lines.iter().cloned().map(|line| div().child(line)))
            })
            .build(window, cx)
        })
        .into_any_element()
}

fn period(duration: Option<&str>) -> String {
    let Some(value) = duration else {
        return "Limit".into();
    };
    for (prefix, suffix, unit) in [
        ("PT", "H", "godz."),
        ("PT", "M", "min"),
        ("PT", "S", "s"),
        ("P", "D", "dni"),
        ("P", "W", "tyg."),
        ("P", "M", "mies."),
        ("P", "Y", "r."),
    ] {
        if let Some(n) = value
            .strip_prefix(prefix)
            .and_then(|v| v.strip_suffix(suffix))
        {
            return match (n, unit) {
                ("1", "dni") => "1 dzień".into(),
                _ => format!("{n} {unit}"),
            };
        }
    }
    "Limit".into()
}

fn reset(at: &str) -> String {
    let Some((date, rest)) = at.split_at_checked(16) else {
        return String::new();
    };
    let zone = if rest.ends_with('Z') {
        "UTC"
    } else {
        rest.get(rest.len().saturating_sub(6)..).unwrap_or_default()
    };
    format!("  ·  reset {} {zone}", date.replace('T', " "))
}

fn percent(window: &QuotaWindow) -> String {
    match window.basis_points {
        1..=49 => "<1%".into(),
        n => format!("{}%", (n as f64 / 100.).round()),
    }
}

fn quota_details(provider: &str, windows: &[QuotaWindow]) -> Vec<String> {
    let mut rows = vec![format!("{} · wykorzystanie limitów", agent_label(provider))];
    for window in windows {
        rows.push(format!(
            "{}  ·  {}{}",
            period(window.window.as_deref()),
            percent(window),
            window.resets_at.as_deref().map(reset).unwrap_or_default()
        ));
    }
    rows
}

impl Workspace {
    pub(super) fn load_quotas(engine: &EngineHandle, cx: &mut Context<Self>) {
        let request = engine.quotas();
        cx.spawn(async move |this, cx| {
            if let Ok(saved) = request.await {
                let _ = this.update(cx, |this, cx| {
                    for (profile, windows) in saved {
                        this.quotas.entry(profile).or_insert(windows);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn receive_quota(&mut self, key: usize, event: &Event) {
        if let Event::Quota(_, windows) = event
            && let Some(chat) = self
                .chats
                .iter()
                .chain(self.preview.iter())
                .find(|chat| chat.key == key)
        {
            self.quotas
                .insert(chat.profile.name.into(), windows.clone());
        }
    }

    pub(super) fn spend_visible(&self, chat: &Chat) -> bool {
        shows_spend(self.quotas.get(chat.profile.name))
    }

    pub(super) fn composer_usage(&self, chat: &Chat, p: &Palette) -> Option<AnyElement> {
        let mut items = Vec::new();
        if let Some(c) = chat.context.filter(|c| c.size > 0) {
            let ratio = (c.used as f32 / c.size as f32).clamp(0., 1.);
            let color = if ratio >= 0.9 { p.warning } else { p.accent };
            items.push(
                v_flex()
                    .gap(px(2.))
                    .child(hint(
                        "context",
                        format!("{} / {}", compact(c.used), compact(c.size)),
                        vec![format!("Kontekst  {} z {} tokenów", c.used, c.size)],
                    ))
                    .child(
                        div()
                            .w_full()
                            .h(px(3.))
                            .rounded_full()
                            .bg(p.input)
                            .child(div().h_full().w(relative(ratio)).rounded_full().bg(color)),
                    )
                    .into_any_element(),
            );
        }
        let mut totals = std::collections::BTreeMap::<&str, i64>::new();
        for cost in chat.turns.iter().filter_map(|t| t.usage.cost.as_ref()) {
            let total = totals.entry(&cost.currency).or_default();
            *total = total.saturating_add(cost.micros);
        }
        if !totals.is_empty() && self.spend_visible(chat) {
            let sum = totals
                .into_iter()
                .map(|(currency, n)| price(n, currency))
                .collect::<Vec<_>>()
                .join(" + ");
            items.push(hint(
                "chat-spend",
                sum,
                vec!["Suma zgłoszonych kosztów rozmowy".into()],
            ));
        }
        if let Some(windows) = self.quotas.get(chat.profile.name)
            && let Some(high) = windows.iter().max_by_key(|w| w.basis_points)
        {
            let label = format!("{} · {}", period(high.window.as_deref()), percent(high));
            items.push(hint(
                "provider-quota",
                label,
                quota_details(chat.profile.name, windows),
            ));
        }
        (!items.is_empty()).then(|| {
            h_flex()
                .flex_wrap()
                .gap_3()
                .px_2()
                .h_auto()
                .text_xs()
                .text_color(p.text_muted)
                .children(items)
                .into_any_element()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{QuotaWindow, compact, price, quota_details, shows_spend};

    #[test]
    fn spend_is_hidden_only_for_accounts_with_plan_limits() {
        // No quota support (Kilo), or an API key that cleared the windows.
        assert!(shows_spend(None));
        assert!(shows_spend(Some(&vec![])));
        let unused = QuotaWindow {
            basis_points: 0,
            window: Some("PT5H".into()),
            resets_at: None,
        };
        assert!(!shows_spend(Some(&vec![unused])));
    }

    #[test]
    fn numbers_stay_compact_and_tiny_costs_do_not_look_free() {
        assert_eq!(compact(53000), "53k");
        assert_eq!(compact(200000), "200k");
        assert_eq!(compact(1520), "1,5k");
        assert_eq!(price(123000, "USD"), "0,123 $");
        assert_eq!(price(1, "USD"), "<0,001 $");
        assert_eq!(price(0, "USD"), "0 $");
    }

    #[test]
    fn tooltip_lists_each_window_with_reset_and_public_provider_label() {
        let windows = [
            QuotaWindow {
                basis_points: 4200,
                window: Some("PT5H".into()),
                resets_at: Some("2026-12-13T14:00:00.000Z".into()),
            },
            QuotaWindow {
                basis_points: 9000,
                window: Some("P7D".into()),
                resets_at: Some("2026-12-18T10:52:11+01:00".into()),
            },
        ];
        let lines = quota_details("Claude Code", &windows);
        assert!(lines[0].starts_with("Claude ·"));
        assert_eq!(lines[1], "5 godz.  ·  42%  ·  reset 2026-12-13 14:00 UTC");
        assert_eq!(lines[2], "7 dni  ·  90%  ·  reset 2026-12-18 10:52 +01:00");
    }
}
