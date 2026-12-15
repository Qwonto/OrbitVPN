//! Local import form. The result view receives counters, never server names,
//! addresses, the fetched response, or the user's source text.
use crate::{
    ACTIVE, ALERT, BG, DIM, FRAME, INK, MINT, action, label, review::Changes, subscription,
};
use eframe::egui::*;

const INLINE_BYTES: usize = 4096;
const FIELD_ID: &str = "orbit-private-import";

pub fn forget(ctx: &Context) {
    let id = Id::new(FIELD_ID);
    if let Some(mut history) = TextEdit::load_state(ctx, id) {
        history.clear_undoer();
        TextEdit::store_state(ctx, id, history);
    }
    ctx.memory_mut(|m| m.surrender_focus(id));
}

pub fn input(ui: &mut Ui, source: &mut String) -> bool {
    label(
        ui,
        "Вставьте HTTPS-адрес, VLESS, список ссылок или конфигурацию Mihomo.",
        13.,
        DIM,
    );
    let id = Id::new(FIELD_ID);
    // Avoid shaping millions of password bullets on each frame. A large
    // paste is treated as one complete subscription, never a partial URL.
    if ui.memory(|m| m.has_focus(id)) {
        let paste = ui.input_mut(|input| {
            let at = input.events.iter().position(|event| {
                matches!(event,
                    Event::Paste(value) if value.len().saturating_add(source.len()) > INLINE_BYTES
                )
            })?;
            match input.events.remove(at) {
                Event::Paste(mut value) => {
                    // Preserve an over-limit sentinel, never silently accept a prefix.
                    if value.len() > subscription::CAP {
                        value.truncate(value.floor_char_boundary(subscription::CAP + 4));
                    }
                    Some(value)
                }
                _ => None,
            }
        });
        if let Some(value) = paste {
            *source = value;
            forget(ui.ctx());
        }
    }
    if source.len() > INLINE_BYTES {
        ui.horizontal_wrapped(|ui| {
            label(
                ui,
                &format!("Список скрыт · {} КиБ", source.len().div_ceil(1024)),
                14.,
                INK,
            );
            if action(ui, "Очистить", false, vec2(98., 33.)).clicked() {
                source.clear();
                forget(ui.ctx());
            }
        });
    } else {
        ScrollArea::vertical()
            .id_salt("private-import")
            .max_height(90.)
            .show(ui, |ui| {
                ui.add(
                    TextEdit::multiline(source)
                        .id(id)
                        .password(true)
                        .char_limit(INLINE_BYTES + 1)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("Ссылка или список · содержимое скрыто"),
                );
            });
    }
    if source.len() > subscription::CAP {
        label(
            ui,
            "Размер больше 2 МБ. Очистите поле и вставьте список поменьше.",
            13.,
            ALERT,
        );
        return false;
    }
    let remote = source.trim().starts_with("https://");
    if remote {
        label(
            ui,
            "При проверке Orbit запросит подписку у провайдера и передаст ему идентификатор устройства (HWID). Список пока не заменится.",
            12.5,
            ALERT,
        );
    } else {
        label(
            ui,
            "Проверка на этом устройстве. Серверы не опрашиваются.",
            12.5,
            DIM,
        );
    }
    let title = if remote {
        "Загрузить и проверить"
    } else {
        "Проверить список"
    };
    ui.add_enabled_ui(!source.trim().is_empty(), |ui| {
        action(ui, title, true, vec2(201., 38.)).clicked()
    })
    .inner
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Selection {
    Review,
    Edit,
    Apply,
}

pub fn summary(ui: &mut Ui, changes: Changes, hours: u32) -> Selection {
    let c = changes;
    ui.horizontal(|ui| {
        label(ui, &format!("Серверов: {}", c.previous), 16., DIM);
        let (arrow, _) = ui.allocate_exact_size(vec2(19., 20.), Sense::hover());
        let center = arrow.center();
        ui.painter().line_segment(
            [center - vec2(8., 0.), center + vec2(6., 0.)],
            Stroke::new(1.4_f32, DIM),
        );
        crate::icon(ui.painter(), center + vec2(5., 0.), crate::Icon::Arrow, DIM);
        ui.label(
            RichText::new(c.total.to_string())
                .size(18.)
                .strong()
                .color(INK),
        );
    });
    let x_gap = ui.spacing().item_spacing.x;
    let width = ((ui.available_width() - 2. * x_gap) / 3.).floor();
    ui.horizontal(|ui| {
        for (caption, count, ink) in [
            ("Добавится", c.added, MINT),
            ("Останется", c.kept, INK),
            (
                "Исчезнет",
                c.removed,
                if c.removed > 0 { ALERT } else { DIM },
            ),
        ] {
            let (rect, _) = ui.allocate_exact_size(vec2(width, 70.), Sense::hover());
            let bg = if ink == MINT { ACTIVE } else { BG };
            ui.painter().rect_filled(rect, 9, bg);
            ui.painter()
                .rect_stroke(rect, 9, Stroke::new(1_f32, FRAME), StrokeKind::Inside);
            ui.painter().text(
                rect.left_top() + vec2(12., 11.),
                Align2::LEFT_TOP,
                caption,
                FontId::proportional(12.5),
                DIM,
            );
            ui.painter().text(
                rect.left_bottom() + vec2(12., -8.),
                Align2::LEFT_BOTTOM,
                count.to_string(),
                FontId::proportional(23.),
                ink,
            );
        }
    });
    ui.add_space(4.);
    if c.rejected > 0 || c.duplicates > 0 {
        label(
            ui,
            &format!(
                "Неподдерживаемых записей: {}. Повторов: {}.",
                c.rejected, c.duplicates
            ),
            13.,
            if c.rejected > 0 { ALERT } else { DIM },
        );
    }
    if c.over_limit > 0 {
        label(
            ui,
            &format!("Максимум 1 000 серверов. Сверх лимита: {}.", c.over_limit),
            13.,
            ALERT,
        );
    }
    if c.unsecured > 0 {
        label(
            ui,
            &format!(
                "Без TLS или REALITY: {}. Уточните защиту у провайдера.",
                c.unsecured
            ),
            13.,
            ALERT,
        );
    }
    let policy = if c.remote && hours != 0 {
        format!("Автообновление: раз в {hours} ч.")
    } else if c.remote {
        "Автообновление выключено.".to_string()
    } else {
        "Вставленный список не обновляется автоматически.".to_string()
    };
    label(ui, &policy, 12.5, DIM);
    label(
        ui,
        "Проверен только формат. Доступность серверов можно проверить после сохранения.",
        12.5,
        DIM,
    );
    ui.add_space(5.);
    let action_name = if c.previous == 0 {
        "Сохранить список"
    } else {
        "Заменить список"
    };
    ui.horizontal_wrapped(|ui| {
        if action(ui, action_name, true, vec2(169., 38.)).clicked() {
            return Selection::Apply;
        }
        if action(ui, "Изменить", false, vec2(114., 38.)).clicked() {
            return Selection::Edit;
        }
        Selection::Review
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(events: Vec<Event>) -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(448., 500.))),
            events,
            ..Default::default()
        }
    }
    fn text(output: &FullOutput) -> Vec<(String, Rect)> {
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(line) => {
                    Some((line.galley.text().to_owned(), line.visual_bounding_rect()))
                }
                _ => None,
            })
            .collect()
    }
    #[test]
    fn only_a_deliberate_click_replaces_or_edits_the_list() {
        let changes = Changes {
            previous: 1000,
            total: 999,
            added: 2,
            kept: 997,
            removed: 3,
            rejected: 12,
            duplicates: 3,
            over_limit: 99,
            unsecured: 1,
            remote: true,
        };
        for (caption, expect) in [
            ("Заменить список", Selection::Apply),
            ("Изменить", Selection::Edit),
        ] {
            let context = Context::default();
            crate::configure_theme(&context);
            let mut action = Selection::Review;
            let initial = context.run_ui(frame(vec![]), |ui| {
                ui.set_width(448.);
                action = summary(ui, changes, 6);
            });
            assert_eq!(action, Selection::Review);
            assert!(initial.platform_output.commands.is_empty());
            let labels = text(&initial);
            for (name, box_) in &labels {
                assert!(
                    box_.right() <= 449. && box_.bottom() <= 500.,
                    "clipped text: {name}"
                );
            }
            let pos = labels
                .iter()
                .find(|(t, _)| t == caption)
                .expect("button visible")
                .1
                .center();
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            for pressed in [true, false] {
                let frame = context.run_ui(
                    frame(vec![Event::PointerMoved(pos), button(pressed)]),
                    |ui| {
                        ui.set_width(448.);
                        action = summary(ui, changes, 6);
                    },
                );
                assert_eq!(action, if pressed { Selection::Review } else { expect });
                assert!(frame.platform_output.commands.is_empty());
            }
        }
    }
    #[test]
    fn pasted_credentials_never_appear_in_painted_text() {
        let context = Context::default();
        let mut value = "https://provider.example.invalid/private_token".to_string();
        let render = context.run_ui(frame(vec![]), |ui| assert!(!input(ui, &mut value)));
        let labels = text(&render);
        assert!(labels.iter().any(|(t, _)| t.contains("HWID")));
        assert!(
            labels
                .iter()
                .all(|(t, _)| !t.contains("private_token") && !t.contains("example.invalid"))
        );
        assert!(render.platform_output.commands.is_empty());
    }
    #[test]
    fn large_paste_keeps_every_record_and_rejects_input_over_two_mib() {
        for repeat in [300, 60_000] {
            let context = Context::default();
            let mut value = String::new();
            let id = Id::new(FIELD_ID);
            let _ = context.run_ui(frame(vec![]), |ui| {
                input(ui, &mut value);
                ui.memory_mut(|m| m.request_focus(id));
            });
            let data = "vless://key@fixture.example.invalid:443#Secret\n".repeat(repeat);
            let render = context.run_ui(frame(vec![Event::Paste(data.clone())]), |ui| {
                assert!(!input(ui, &mut value));
            });
            let ok = data.len() <= subscription::CAP;
            assert_eq!(
                text(&render).iter().any(|(t, _)| t == "Проверить список"),
                ok
            );
            if ok {
                assert!(data == value);
            } else {
                assert!(value.len() > subscription::CAP);
            }
            assert!(text(&render).iter().all(|(t, _)| !t.contains("Secret")));
        }
    }
}
