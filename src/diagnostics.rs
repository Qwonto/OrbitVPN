//! A support summary built exclusively from typed, non-identifying state.
//! Never add log lines, user strings, addresses, configuration, or paths.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Attempt {
    #[default]
    None,
    Verified,
    Unverified,
    Unsuccessful,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Tunnel,
    Proxy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    pub mode: Mode,
    pub verified_on_start: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub selected_mode: Mode,
    pub session: Option<Session>,
    pub last_attempt: Attempt,
    pub worker_available: bool,
    pub operation_pending: bool,
}

impl Mode {
    fn description(self) -> &'static str {
        match self {
            Self::Tunnel => "VPN для Windows (TUN)",
            Self::Proxy => "Локальный HTTP-прокси",
        }
    }
}

impl Report {
    pub fn render(self) -> String {
        let session = match (self.worker_available, self.session) {
            (false, _) => "Неизвестно: рабочий процесс недоступен",
            (true, Some(session)) => session.mode.description(),
            (true, None) => "Нет",
        };
        let verified_on_start = match (self.worker_available, self.session) {
            (false, _) => "Недоступно",
            (true, Some(session)) if session.verified_on_start => "Пройдена",
            (true, Some(_)) => "Не пройдена",
            (true, None) => "Нет активного сеанса",
        };
        let last_attempt = match self.last_attempt {
            Attempt::None => "Нет результата в этом запуске",
            Attempt::Verified => "Проверка пройдена",
            Attempt::Unverified => "Сеанс запущен, проверка не пройдена",
            Attempt::Unsuccessful => "Не завершилась успешно",
        };
        let worker = match (self.worker_available, self.operation_pending) {
            (false, _) => "Недоступен",
            (true, true) => "Доступен; интерфейс ждёт ответ",
            (true, false) => "Доступен",
        };
        format!(
            "Orbit VPN {version} · отчёт v1\n\
             Платформа: {os}/{arch}\n\
             Выбранный режим: {mode}\n\
             Активный сеанс: {session}\n\
             Проверка при запуске сеанса: {verified_on_start}\n\
             Последняя попытка: {last_attempt}\n\
             Рабочий процесс: {worker}\n",
            version = env!("CARGO_PKG_VERSION"),
            os = std::env::consts::OS,
            arch = std::env::consts::ARCH,
            mode = self.selected_mode.description(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> Report {
        Report {
            selected_mode: Mode::Tunnel,
            session: None,
            last_attempt: Attempt::None,
            worker_available: true,
            operation_pending: false,
        }
    }

    #[test]
    fn fresh_summary_is_exactly_the_public_allowlist() {
        assert_eq!(
            snapshot().render(),
            format!(
                "Orbit VPN {} · отчёт v1\n\
                 Платформа: {}/{}\n\
                 Выбранный режим: VPN для Windows (TUN)\n\
                 Активный сеанс: Нет\n\
                 Проверка при запуске сеанса: Нет активного сеанса\n\
                 Последняя попытка: Нет результата в этом запуске\n\
                 Рабочий процесс: Доступен\n",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
            )
        );
    }

    #[test]
    fn keeps_an_open_proxy_distinct_from_a_verified_session() {
        let mut report = snapshot();
        report.selected_mode = Mode::Proxy;
        report.session = Some(Session {
            mode: Mode::Proxy,
            verified_on_start: false,
        });
        report.last_attempt = Attempt::Unverified;
        report.operation_pending = true;
        let preview = report.render();
        assert!(preview.contains("Активный сеанс: Локальный HTTP-прокси"));
        assert!(preview.contains("Проверка при запуске сеанса: Не пройдена"));
        assert!(preview.contains("Последняя попытка: Сеанс запущен, проверка не пройдена"));
        assert!(preview.contains("интерфейс ждёт ответ"));

        report.session.as_mut().unwrap().verified_on_start = true;
        report.last_attempt = Attempt::Verified;
        assert!(
            report
                .render()
                .contains("Проверка при запуске сеанса: Пройдена")
        );
    }

    #[test]
    fn does_not_report_a_stale_session_as_active_when_worker_stops() {
        let report = Report {
            session: Some(Session {
                mode: Mode::Tunnel,
                verified_on_start: true,
            }),
            worker_available: false,
            operation_pending: true,
            last_attempt: Attempt::Unsuccessful,
            ..snapshot()
        }
        .render();
        assert!(report.contains("Активный сеанс: Неизвестно: рабочий процесс недоступен"));
        assert!(report.contains("Последняя попытка: Не завершилась успешно"));
        assert!(report.contains("Проверка при запуске сеанса: Недоступно"));
        assert!(!report.contains("интерфейс ждёт ответ"));
    }
}
