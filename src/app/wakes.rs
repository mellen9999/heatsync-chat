// the next wake of the event loop, picked from every deadline the app keeps. each deadline runs its own tick first;
// one still due after that is a bug (or a wait on something outside the app), and handing the loop a time that has
// already passed makes it go round again at once, forever: one core, 200k trips a second. so a due time is never
// returned as it is. it is floored to a short wait, and the name is reported so the owner can be found
use std::time::{Duration, Instant};

// short enough that a real timer one tick late is not seen, long enough that the worst case is ten wakes a second
use super::App;

impl App {
  // every deadline, after its tick ran, as the loop's next wake
  pub(super) fn next_wake(&mut self, now: Instant, anim: Option<Instant>, anim_due: bool) -> Option<Instant> {
    // a frame asked for is waited on, not asked for again; with no window nothing will ever draw it, so the guard names it
    let anim_at = match self.anim_ask {
      Some(a) if anim_due && self.gfx.is_some() => Some(a + FLOOR),
      _ => anim,
    };
    let picked = pick(
      now,
      &[
        ("flood", self.flood),
        ("screen reader", self.ax_due()),
        ("anim", anim_at),
        ("trim", self.trim_at),
        ("replay", self.replay_due),
        ("pick scroll", self.picking.due),
        ("mute", self.mute_due),
        ("peek", self.peek_due),
        ("tag", self.tag_due()),
        ("gifs", self.gifs.due()),
        ("search box", self.omni.due()),
        ("picker search", self.pick_due),
        ("catalog warm", self.warm.due),
        ("tab warm", self.tabwarm.due),
        ("list top-up", self.top_up_due()),
        ("alert peek", self.peek_due()),
        ("update", self.upd.due),
        ("heat", self.heat_due),
        ("feed heat", self.feed_heat_due),
        ("pace", self.pace_due),
        ("own wait", self.own_wait.due(now)),
        ("own copy", self.own_copy.due(now)),
        ("ticket wait", self.tickets.due(now)),
        ("tab card", self.tabcard_due()),
        ("flash", self.flash_due),
        ("resend", self.resend_due(now)),
        ("streamer", self.streamer.due),
        ("notify pace", self.notify_pace.due()),
        ("live pace", self.live_pace.due()),
        ("mentions save", self.mentions_save),
        ("held", self.held.due()),
        ("hold", self.hold_due()),
        ("upload retry", self.res.images.own_due()),
        ("ui state", self.ui_state_due(now)),
        ("following", self.following_due()),
        ("live", self.live_due()),
        ("community mutes", self.crowd_due()),
        ("mod log watch", self.modwatch_due()),
        ("pushed", self.pushed_due()),
        ("dm typing", self.typing_due()),
        ("prediction", self.pred_due(now)),
        ("prediction second", self.pred_bar.sec.filter(|_| !self.occluded)),
        ("lock second", self.lock_sec.filter(|_| !self.occluded)),
      ],
    );
    for name in self.spun.fresh(&picked.stale) {
      eprintln!("loop: {name} was still due after its tick; the loop wakes for it at most every 100ms");
    }
    picked.at
  }
}

pub(super) const FLOOR: Duration = Duration::from_millis(100);

pub(super) struct Pick {
  pub at: Option<Instant>,
  // the deadlines that were still due, in list order
  pub stale: Vec<&'static str>,
}

// `list` is every deadline after its tick ran: name and the time it waits for
pub(super) fn pick(now: Instant, list: &[(&'static str, Option<Instant>)]) -> Pick {
  let mut stale = Vec::new();
  let at = list
    .iter()
    .filter_map(|&(name, at)| {
      let at = at?;
      if at > now {
        return Some(at);
      }
      stale.push(name);
      Some(now + FLOOR)
    })
    .min();
  Pick { at, stale }
}

// the names already reported this run: each is said once, not on every wake
#[derive(Default)]
pub(super) struct Said(Vec<&'static str>);

impl Said {
  pub(super) fn fresh(&mut self, names: &[&'static str]) -> Vec<&'static str> {
    let new: Vec<&'static str> = names.iter().copied().filter(|n| !self.0.contains(n)).collect();
    self.0.extend(&new);
    new
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  // an hour on from the real clock: `at` looks back from it, and a just-booted windows box has no Instant that old
  fn base() -> Instant {
    Instant::now() + Duration::from_secs(3600)
  }

  fn at(now: Instant, ms: i64) -> Option<Instant> {
    Some(if ms >= 0 { now + Duration::from_millis(ms as u64) } else { now - Duration::from_millis((-ms) as u64) })
  }

  #[test]
  fn a_deadline_that_stays_due_is_floored_never_returned_as_it_is() {
    let now = base();
    for ms in [0, -1, -5_000] {
      let p = pick(now, &[("late", at(now, ms))]);
      assert_eq!(p.at, Some(now + FLOOR), "{ms}ms");
      assert_eq!(p.stale, ["late"]);
    }
  }

  #[test]
  fn healthy_deadlines_pass_through_and_the_soonest_wins() {
    let now = base();
    let p = pick(now, &[("a", at(now, 900)), ("none", None), ("b", at(now, 300)), ("c", at(now, 5_000))]);
    assert_eq!(p.at, at(now, 300));
    assert!(p.stale.is_empty());
    assert_eq!(pick(now, &[("none", None)]).at, None, "nothing waiting: the loop sleeps until an event");
  }

  #[test]
  fn a_floored_one_never_hides_a_sooner_healthy_one() {
    let now = base();
    let p = pick(now, &[("late", at(now, -1)), ("soon", at(now, 10))]);
    assert_eq!(p.at, at(now, 10));
    assert_eq!(p.stale, ["late"]);
    let p = pick(now, &[("late", at(now, -1)), ("far", at(now, 60_000))]);
    assert_eq!(p.at, Some(now + FLOOR), "the floor beats a far deadline");
  }

  #[test]
  fn the_offender_is_named_once() {
    let mut said = Said::default();
    assert_eq!(said.fresh(&["a", "b"]), ["a", "b"]);
    assert!(said.fresh(&["a", "b"]).is_empty());
    assert_eq!(said.fresh(&["b", "c"]), ["c"]);
  }
}
