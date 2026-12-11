//! How the phone's secure hardware turns a credential down. The secure
//! world behind the credential service and the secure element behind the
//! weaver both count the wrong answers and hold off further tries once
//! there have been too many, and each says which of the two it is doing.
//! What they say travels as the error it is, apart from every other way
//! opening a user's files can fail, so the page that asked for the
//! credential can say it in the user's own language and wait as long as
//! the hardware does.

use std::fmt;
use std::time::Duration;

/// Why the secure hardware kept a user's secret back from the credential
/// it was shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The credential is not the one it recognises, and it takes the next
    /// try at once.
    Wrong,
    /// It takes no further try yet: for this long from its answer, where it
    /// says how long. It answers so to a wrong credential that earned a
    /// wait, and to any try made during one.
    HoldingOff(Option<Duration>),
}

impl Refused {
    /// The refusal `e` tells of, where the secure hardware turning the
    /// credential down is why the work failed.
    pub fn told_by(e: &anyhow::Error) -> Option<Refused> {
        e.downcast_ref::<Refused>().copied()
    }

    /// The hardware holds off further tries, and gave `wait_ms` as how long
    /// in milliseconds: that long where it is a length of time at all.
    pub(crate) fn holding_off(wait_ms: i64) -> Refused {
        Refused::HoldingOff(u64::try_from(wait_ms).ok().filter(|ms| *ms > 0).map(Duration::from_millis))
    }

    /// The hardware does not recognise the credential, and gave `wait_ms`
    /// as how long in milliseconds before it takes the next try: at once
    /// where that is no length of time.
    pub(crate) fn wrong(wait_ms: i64) -> Refused {
        match Refused::holding_off(wait_ms) {
            Refused::HoldingOff(None) => Refused::Wrong,
            waiting => waiting,
        }
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Refused::Wrong => write!(f, "the phone's secure hardware does not recognise that credential"),
            Refused::HoldingOff(None) => write!(f, "the phone's secure hardware is holding off further tries"),
            Refused::HoldingOff(Some(wait)) => {
                write!(f, "the phone's secure hardware is holding off further tries for another {} seconds", wait.as_millis().div_ceil(1000))
            }
        }
    }
}

impl std::error::Error for Refused {}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn a_refusal_is_found_under_what_the_callers_added() {
        let failed: anyhow::Result<()> = Err(Refused::Wrong.into());
        let e = failed.context("read slot 3 of the weaver").context("open the files of user 0").unwrap_err();
        assert_eq!(Refused::told_by(&e), Some(Refused::Wrong));
        let over = anyhow::anyhow!("the service refused the call").context(Refused::HoldingOff(None)).context("check the credential");
        assert_eq!(Refused::told_by(&over), Some(Refused::HoldingOff(None)));
    }

    #[test]
    fn any_other_failure_tells_of_none() {
        let e = anyhow::anyhow!("the secure world does not recognise that credential").context("open the files of user 0");
        assert_eq!(Refused::told_by(&e), None, "the words of an error are not what it is");
    }

    #[test]
    fn a_wait_counts_only_where_it_is_a_length_of_time() {
        let half_a_minute = Refused::HoldingOff(Some(Duration::from_millis(29_001)));
        assert_eq!(Refused::wrong(29_001), half_a_minute, "a wrong credential that earned a wait");
        assert_eq!(Refused::wrong(0), Refused::Wrong);
        assert_eq!(Refused::wrong(-1), Refused::Wrong);
        assert_eq!(Refused::holding_off(29_001), half_a_minute);
        assert_eq!(Refused::holding_off(0), Refused::HoldingOff(None), "held off, for a time it did not tell");
        assert!(half_a_minute.to_string().ends_with("for another 30 seconds"));
    }
}
