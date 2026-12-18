//! Der Takt der eigenen Zeitgeber des Dienstes (GitHub #206).
//!
//! Der Dienst hat Aufgaben, die nach einer Uhr laufen und nicht nach einer
//! Anfrage: die Runde der Agent-Updates (zehn Minuten nach dem Start, dann
//! stündlich), den täglichen Aufräumlauf von Aufzeichnung und Audit-Kette und,
//! bei Socket-Aktivierung, den Wächter über ein ersetztes Programm. Jede davon
//! nimmt ihre Spanne aus [`Pace::of`] des Takts [`current`]. Im Betrieb gibt das die Spanne
//! unverändert zurück.
//!
//! Der End-to-End-Test `no_request_on_its_own` muss jeden dieser Zeitgeber
//! einmal ganz durchlaufen sehen, ohne einen Tag zu warten. Er setzt dafür
//! [`ENV`] auf einen Teiler; jede Spanne wird dann um ihn kürzer, nie kürzer
//! als [`FLOOR`]. Nur ein Bau mit `debug_assertions` liest die Variable; ein
//! Release-Bau, wie ihn das Paket ausliefert, läuft immer im echten Takt.
//! Jeder Zeitgeber schreibt bei jedem Auslösen eine Zeile mit dem Ziel
//! [`LOG_TARGET`] auf Stufe `debug`; an ihr zählt der Test die Durchläufe.

use std::sync::OnceLock;
use std::time::Duration;

/// Die Variable, die den Takt in einem Testbau verkürzt: ein Teiler größer
/// als 1. Jeder andere Wert lässt den echten Takt stehen.
pub const ENV: &str = "HUMANITL_TEST_PACE";

/// Die kürzeste Spanne, die ein verkürzter Zeitgeber bekommt: kurz genug für
/// einen Test, lang genug, dass keine Schleife den Prozessor füllt.
pub const FLOOR: Duration = Duration::from_millis(10);

/// Das `tracing`-Ziel der Zeile, die jeder eigene Zeitgeber beim Auslösen
/// schreibt.
pub const LOG_TARGET: &str = "humanitl::timer";

/// Der Takt der eigenen Zeitgeber: der echte oder, nur in einem Testbau, ein
/// verkürzter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    divisor: u32,
}

impl Pace {
    /// Der echte Takt.
    pub const REAL: Self = Self { divisor: 1 };

    /// Der Takt aus [`ENV`], in einem Release-Bau immer [`Pace::REAL`].
    pub fn from_env() -> Self {
        if !cfg!(debug_assertions) {
            return Self::REAL;
        }
        std::env::var(ENV)
            .ok()
            .and_then(|value| Self::parse(&value))
            .unwrap_or(Self::REAL)
    }

    /// Ein Teiler größer als 1, sonst nichts.
    fn parse(value: &str) -> Option<Self> {
        value
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|divisor| *divisor > 1)
            .map(|divisor| Self { divisor })
    }

    /// Die Spanne `period` in diesem Takt.
    pub fn of(self, period: Duration) -> Duration {
        if self.divisor <= 1 {
            return period;
        }
        (period / self.divisor).max(FLOOR)
    }
}

/// Der Takt dieses Prozesses, beim ersten Blick aus [`Pace::from_env`]
/// gelesen und danach fest.
pub fn current() -> Pace {
    static CURRENT: OnceLock<Pace> = OnceLock::new();
    *CURRENT.get_or_init(Pace::from_env)
}

/// Schreibt die Zeile, an der ein Test das Auslösen eines eigenen Zeitgebers
/// sieht.
pub fn fired(timer: &'static str) {
    tracing::debug!(target: LOG_TARGET, timer, "own timer fired");
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::time::Duration;

    use super::{FLOOR, Pace};

    #[test]
    fn the_real_pace_keeps_every_period() {
        let day = Duration::from_secs(24 * 60 * 60);
        assert_eq!(Pace::REAL.of(day), day);
        assert_eq!(Pace::REAL.of(Duration::ZERO), Duration::ZERO);
    }

    #[test]
    fn a_test_pace_divides_but_never_below_the_floor() {
        let pace = Pace::parse("86400").unwrap();
        assert_eq!(pace.of(Duration::from_secs(86_400)), Duration::from_secs(1));
        assert_eq!(pace.of(Duration::from_secs(10)), FLOOR);
    }

    #[test]
    fn only_a_divisor_above_one_changes_the_pace() {
        for value in ["", "0", "1", "-5", "fast", "1.5"] {
            assert_eq!(Pace::parse(value), None, "{value:?}");
        }
    }
}
