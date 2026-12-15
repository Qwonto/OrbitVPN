//! Two-phase import. Inspecting never changes the active pool, refresh policy,
//! or stored preferences. Only the exact checked payload can be committed.
use crate::{
    preferences::{self, Preferences},
    probe::Method,
    subscription::{self, Country, Node, Subscription},
};
use std::collections::HashSet;
use std::io;

pub const BUSY: &str = "Сначала отключите VPN или локальный прокси. Список не изменён.";
pub const STALE: &str = "Список обновился. Проверьте подписку ещё раз перед заменой.";
const SAVE_ERROR: &str = "Не удалось сохранить подписку в Windows. Старый список не заменён. Проверьте доступ к профилю и место на диске.";

/// Only counts and flags are allowed on this side of the UI boundary.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Changes {
    pub previous: usize,
    pub total: usize,
    pub added: usize,
    pub kept: usize,
    pub removed: usize,
    pub rejected: usize,
    pub duplicates: usize,
    pub over_limit: usize,
    pub unsecured: usize,
    pub remote: bool,
}

impl Changes {
    fn compare(previous: &[Node], incoming: &Subscription, remote: bool) -> Self {
        // IDs include authentication settings. Compare them only in memory:
        // neither the key material nor addresses ever enter the summary.
        let mut old: HashSet<_> = previous.iter().map(Node::id).collect();
        let kept = incoming
            .nodes
            .iter()
            .filter(|n| old.remove(&n.id()))
            .count();
        let total = incoming.nodes.len();
        Self {
            previous: previous.len(),
            total,
            added: total - kept,
            kept,
            removed: previous.len() - kept,
            rejected: incoming.rejected,
            duplicates: incoming.duplicates,
            over_limit: incoming.over_limit,
            unsecured: incoming
                .nodes
                .iter()
                .filter(|n| n.security == "none")
                .count(),
            remote,
        }
    }
}

// Do not derive Debug, Serialize or Clone: this single-use value owns secrets.
pub struct Review {
    source: String,
    subscription: Subscription,
    revision: u64,
    pub changes: Changes,
}

impl Review {
    pub fn inspect(
        input: &str,
        countries: &[Country],
        previous: &[Node],
        revision: u64,
    ) -> Result<Self, String> {
        Self::inspect_with(input, previous, revision, |value| {
            subscription::import(value, countries)
        })
    }

    fn inspect_with(
        input: &str,
        previous: &[Node],
        revision: u64,
        parse: impl FnOnce(&str) -> Result<Subscription, String>,
    ) -> Result<Self, String> {
        let source = input.trim();
        if source.is_empty() {
            return Err("Вставьте ссылку VLESS, список или HTTPS-адрес подписки.".into());
        }
        if input.len() > subscription::CAP {
            return Err("Размер подписки больше 2 МБ. Уменьшите список и повторите.".into());
        }
        if source.to_ascii_lowercase().starts_with("http://") {
            return Err("Запросите у провайдера адрес подписки с HTTPS вместо HTTP.".into());
        }
        let remote = source.starts_with("https://");
        if remote && source.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("Вставьте один HTTPS-адрес без пробелов и других строк.".into());
        }
        let subscription = parse(source)?;
        if subscription.nodes.is_empty() {
            return Err("Нет подходящих серверов VLESS. Проверьте ссылку провайдера.".into());
        }
        let changes = Changes::compare(previous, &subscription, remote);
        Ok(Self {
            source: source.to_owned(),
            subscription,
            revision,
            changes,
        })
    }

    pub fn commit(
        self,
        revision: u64,
        connected: bool,
        method: Method,
        refresh_hours: u32,
        save: impl FnOnce(&Preferences) -> io::Result<()>,
    ) -> Result<Preferences, String> {
        if connected {
            return Err(BUSY.into());
        }
        if self.revision != revision {
            return Err(STALE.into());
        }
        let candidate = Preferences {
            source: self.source,
            subscription: Some(self.subscription),
            method,
            refresh_hours,
            refreshed_at: preferences::unix_seconds(),
        };
        // DPAPI and atomic replacement must succeed before the worker swaps
        // the in-memory pool. A second network request would permit a changed
        // remote response to silently replace what the user actually saw.
        save(&candidate).map_err(|_| SAVE_ERROR.to_owned())?;
        Ok(candidate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const A: &str = "vless://private-a@one.example.invalid:443?security=tls#NeverPrint";
    const B: &str = "vless://private-b@two.example.invalid:443?security=tls#Old";
    const C: &str = "vless://private-c@three.example.invalid:443#SecretKey";
    fn parsed(input: &str) -> Subscription {
        subscription::parse(input.as_bytes(), &subscription::countries()).unwrap()
    }
    fn checked() -> Review {
        Review::inspect(C, &subscription::countries(), &parsed(A).nodes, 7).unwrap()
    }

    #[test]
    fn compares_by_identity_without_showing_addresses_or_secrets() {
        let old = parsed(&format!("{A}\n{B}"));
        let old_json = serde_json::to_value(&old).unwrap();
        let data = format!(
            "{}\n{C}\n{C}\nnot-a-link",
            A.replace("NeverPrint", "Renamed")
        );
        let review = Review::inspect(&data, &subscription::countries(), &old.nodes, 7).unwrap();
        assert_eq!(
            review.changes,
            Changes {
                previous: 2,
                total: 2,
                added: 1,
                kept: 1,
                removed: 1,
                rejected: 1,
                duplicates: 1,
                over_limit: 0,
                unsecured: 1,
                remote: false,
            }
        );
        let report = format!("{:?}", review.changes);
        for secret in [
            "private-",
            "SecretKey",
            "example.invalid",
            "NeverPrint",
            "443",
            "vless://",
        ] {
            assert!(!report.contains(secret));
        }
        drop(review); // Cancel: no writes or changes to the saved list.
        assert_eq!(serde_json::to_value(&old).unwrap(), old_json);
    }

    #[test]
    fn rotated_credentials_do_not_count_as_an_unchanged_server() {
        let update = A.replace("private-a", "private-new");
        let review = Review::inspect(&update, &[], &parsed(A).nodes, 1).unwrap();
        assert_eq!(
            (
                review.changes.added,
                review.changes.removed,
                review.changes.kept
            ),
            (1, 1, 0)
        );
    }

    #[test]
    fn invalid_or_mixed_sources_never_reach_loader() {
        let over = "a".repeat(subscription::CAP + 1);
        for input in [
            "",
            "http://example.invalid/x",
            "https://example.invalid/a\nsecond",
            &over,
        ] {
            assert!(Review::inspect_with(input, &[], 0, |_| panic!("unexpected fetch")).is_err());
        }
        assert!(Review::inspect("broken", &[], &[], 0).is_err());
    }

    #[test]
    fn checks_and_saves_exactly_once_and_keeps_settings() {
        let calls = Cell::new(0);
        let source = "https://provider.example.invalid/token-not-shown";
        let review = Review::inspect_with(source, &[], 0, |request| {
            assert_eq!(request, source);
            calls.set(calls.get() + 1);
            Ok(parsed(A))
        })
        .unwrap();
        assert_eq!(calls.get(), 1);
        assert!(review.changes.remote);
        let result = review
            .commit(0, false, Method::Icmp, 24, |candidate| {
                assert_eq!(candidate.source, source);
                assert_eq!(
                    candidate.subscription.as_ref().unwrap().nodes[0].host,
                    "one.example.invalid"
                );
                assert_eq!(candidate.method, Method::Icmp);
                assert_eq!(candidate.refresh_hours, 24);
                assert!(candidate.refreshed_at > 0);
                calls.set(calls.get() + 1);
                Ok(())
            })
            .unwrap();
        assert_eq!(calls.get(), 2);
        assert_eq!(result.source, source);
        let saved = serde_json::to_value(&result).unwrap();
        assert_eq!(saved["subscription"].as_object().unwrap().len(), 3);
        assert!(saved["subscription"].get("duplicates").is_none());
        assert!(saved["subscription"].get("over_limit").is_none());
        let again: Preferences = serde_json::from_value(saved).unwrap();
        assert_eq!(
            again.subscription.unwrap().nodes[0].id(),
            parsed(A).nodes[0].id()
        );
    }

    #[test]
    fn active_session_and_stale_reviews_cannot_write() {
        for (revision, connected, message) in [(7, true, BUSY), (8, false, STALE)] {
            let result =
                checked().commit(revision, connected, Method::Tcp, 6, |_| panic!("no write"));
            assert_eq!(result.err().as_deref(), Some(message));
        }
    }

    #[test]
    fn save_failure_never_exposes_file_paths() {
        let result = checked().commit(7, false, Method::Tcp, 0, |_| {
            Err(io::Error::other("private-file-name and token"))
        });
        assert_eq!(result.err().as_deref(), Some(SAVE_ERROR));
    }

    #[test]
    fn list_limit_is_reported_instead_of_silent_truncation() {
        let links = (0..1002)
            .map(|i| format!("vless://u{i}@x.example.invalid:443"))
            .collect::<Vec<_>>()
            .join("\n");
        let changes = Review::inspect(&links, &[], &[], 1).unwrap().changes;
        assert_eq!(
            (changes.total, changes.over_limit, changes.rejected),
            (1000, 2, 0)
        );
    }

    #[test]
    fn mihomo_duplicates_keep_group_membership_but_are_counted_once() {
        let input = "proxies:\n  - {name: alpha, type: vless, server: one.example.invalid, port: 443, uuid: 5164ed2c-b2ef-4ed1-bc5a-ea64c242c520}\n  - {name: beta, type: vless, server: one.example.invalid, port: 443, uuid: 5164ed2c-b2ef-4ed1-bc5a-ea64c242c520}\nproxy-groups:\n  - {name: Only, type: url-test, proxies: [alpha, beta]}";
        let review = Review::inspect(input, &[], &[], 1).unwrap();
        assert_eq!((review.changes.total, review.changes.duplicates), (1, 1));
        assert_eq!(review.subscription.groups[0].indices, vec![0]);
    }

    #[cfg(not(windows))]
    #[test]
    fn worker_preserves_pool_when_windows_storage_is_unavailable() {
        use crate::runtime::{self, Event, Message};
        use std::{
            sync::{Arc, atomic::AtomicBool},
            time::Duration,
        };
        let (send, receive, worker) = runtime::spawn(
            Arc::new(Vec::new()),
            std::path::PathBuf::new(),
            eframe::egui::Context::default(),
            parsed(A).nodes,
            None,
            Arc::new(AtomicBool::new(false)),
        );
        let inspect = |source: &str| {
            send.send(Message::Inspect(source.into())).unwrap();
            let Event::Inspected(Ok(review)) =
                receive.recv_timeout(Duration::from_secs(3)).unwrap()
            else {
                panic!("worker must produce an isolated review");
            };
            review
        };
        let review = inspect(B);
        assert_eq!(review.changes.removed, 1);
        send.send(Message::Apply(review, Method::Tcp, 0)).unwrap();
        assert!(
            matches!(receive.recv_timeout(Duration::from_secs(3)), Ok(Event::Applied(Err(ref error))) if error == SAVE_ERROR)
        );
        assert_eq!(inspect(A).changes.kept, 1);
        send.send(Message::Exit).unwrap();
        worker.join().unwrap();
    }
}
