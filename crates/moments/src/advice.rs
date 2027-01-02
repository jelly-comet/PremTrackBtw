//! What a coach says about a mistake that is true of any match.

use crate::pick::Reason;

/// A template: words with `{facts}`, and the facts it states without a slot.
#[derive(Debug, Clone, Copy)]
pub struct Say(pub &'static str, pub &'static [&'static str]);

/// Why it matters. General advice, nothing about this match.
pub fn why(reason: Option<&Reason>) -> &'static [Say] {
    match reason {
        Some(Reason::SameEnemy { .. }) => &[
            Say("Whoever just hit you knows exactly where you'll be. Don't be there.", &[]),
            Say("The second round of a fight goes to the one who's ready. That's rarely the one who's hurt.", &[]),
        ],
        Some(Reason::TimeWasTheirs) => &[
            Say("When time works for you, every peek is a present.", &[]),
            Say("The clock wins more rounds than any rifle. Let it work.", &[]),
        ],
        Some(Reason::Ahead | Reason::Pushing { .. }) => &[
            Say("With more players, a quiet round is a won round.", &[]),
            Say("When you're up, an even trade is fine. A free kill isn't.", &[]),
        ],
        Some(Reason::Alone { .. }) => &[
            Say("Die next to a friend and it's a trade. Die alone and it's a donation.", &[]),
            Say("A teammate that far off can only watch. Watching doesn't help.", &[]),
        ],
        Some(Reason::TwoAngles { .. }) => &[
            Say("You can win one duel. Two at once is a lottery.", &[]),
            Say("You've only got one crosshair. Give it one job.", &[]),
        ],
        Some(Reason::Low { .. }) => &[
            Say("On that little health, any hit ends it. So let somebody else find out who's there.", &[]),
            Say("Low health is still a gun. It's just not a shield.", &[]),
        ],
        Some(Reason::Running { .. }) => &[
            Say("A rifle on the run shoots wherever it likes. That's rarely where you're looking.", &[]),
            Say("Half a second of standing still beats ten bullets of hoping.", &[]),
        ],
        Some(Reason::NoGun { .. }) => &[
            Say("Drawing a gun takes about a second. You rarely get one.", &[]),
            Say("You run faster without the gun. You also lose faster.", &[]),
        ],
        Some(Reason::Blind { .. }) => &[
            Say("A flash passes in a moment. Being dead takes longer.", &[]),
            Say("If you can't see them, assume they can see you.", &[]),
        ],
        Some(Reason::CrosshairOff { .. }) => &[
            Say("Every degree you have to turn is time they spend shooting.", &[]),
            Say("The best aim is the one that doesn't have to move.", &[]),
        ],
        Some(Reason::Unused) | None => &[Say("Some rounds just go wrong. That's allowed.", &[])],
    }
}

/// The one thing to do next time. Only advice.
pub fn next(reason: Option<&Reason>) -> &'static [Say] {
    match reason {
        Some(Reason::SameEnemy { .. }) => &[
            Say("So, next time: hit once, move once. Never the same fight from the same spot.", &[]),
            Say("One thing for next time. Somebody hurts you, change your angle before you go again.", &[]),
            Say("Homework. After you're hit, the next peek comes from somewhere else. Or from someone else.", &[]),
            Say("Write this down. Hurt means move. Revenge can wait.", &[]),
        ],
        Some(Reason::TimeWasTheirs) => &[
            Say("Homework. When the clock's on your side, pick a corner, and stay in it.", &[]),
            Say("So, next time the clock's yours, do nothing. Do it really well.", &[]),
        ],
        Some(Reason::Ahead | Reason::Pushing { .. }) => &[
            Say("Next time you're up on players, hold your angle and make them take the risk.", &[]),
            Say("One thing for next time. Ahead on players? Then stay with one of them.", &[]),
        ],
        Some(Reason::Alone { .. }) => &[
            Say("One thing for next time. Before you step out, find your nearest teammate. Too far? Wait.", &[]),
            Say("So, next time, count to three and let a teammate catch up. Then go together.", &[]),
            Say("Homework. Stay close enough to a teammate that they could finish your fight.", &[]),
            Say("Next time, say it out loud: who's coming with me? If it's nobody, neither are you.", &[]),
            Say("One thing for next time. Look at the map before you look at the enemy.", &[]),
            Say("So, next time: if nobody could finish that fight for you, don't start it.", &[]),
            Say("Write this down. Two together, always. You're allowed to be second.", &[]),
        ],
        Some(Reason::TwoAngles { .. }) => &[
            Say("Next time, step out so only one of them can see you. Then do the next one.", &[]),
            Say("One thing for next time. One corner, one enemy, one fight.", &[]),
            Say("Homework. Before you step out, ask who else can see that spot.", &[]),
            Say("So, next time, take it in slices. The wall is your friend, lean on it.", &[]),
        ],
        Some(Reason::Low { .. }) => &[
            Say("Next time you're that low, be the second one out. Let the healthy one go first.", &[]),
            Say("One thing for next time. Low on health? Hold a corner, and let them come.", &[]),
        ],
        Some(Reason::Running { .. }) => &[
            Say("Write this down. Stop, then shoot. In that order.", &[]),
            Say("So, next time: tap the opposite key, feel the stop, then fire.", &[]),
            Say("Homework. Ten minutes of stopping before shooting. Dull. Worth it.", &[]),
            Say("One thing for next time. Feet first, trigger second.", &[]),
            Say("Next time, stand still for one bullet. Just one. It's usually enough.", &[]),
        ],
        Some(Reason::NoGun { .. }) => &[
            Say("Write this down. Gun out before the corner, not after it.", &[]),
            Say("So, next time: if someone could be there, the gun's already in your hands.", &[]),
        ],
        Some(Reason::Blind { .. }) => &[
            Say("Next time you're blind, step back behind something and count to two.", &[]),
            Say("One thing for next time. Blind means back, not forward.", &[]),
        ],
        Some(Reason::CrosshairOff { .. }) => &[
            Say("One thing for next time. Put your crosshair where a head will be, then step out.", &[]),
            Say("So, next time: aim at the corner first, then go round it.", &[]),
        ],
        Some(Reason::Unused) | None => &[
            Say("So nothing dramatic for next time. After every kill, move a step before you look again.", &[]),
            Say("One small thing for next time. When a fight's done, reload behind something, then look.", &[]),
            Say("And keep a note of what you did well. It's easier to repeat that way.", &[]),
            Say("If you want homework: watch this one back, and count how often you stood still.", &[]),
            Say("One thing for next time. Before a round starts, say out loud what you'll do first.", &[]),
            Say("So, next time you're winning a fight, ask who heard it. Then move.", &[]),
            Say("Homework anyway. Pick one of those fights, and find a safer way to win it.", &[]),
            Say("One small thing. Tell your team what you see, before you shoot at it.", &[]),
            Say("For next time: after a good round, play the next one a little slower. That's where people give it back.", &[]),
            Say("Next time you win the first fight, stop. Breathe. Then pick the second one.", &[]),
            Say("One thing to try. Learn a single new grenade this week. Just one. Use it until it's boring.", &[]),
            Say("Homework, if you must. Play five minutes of aim practice before you queue, not after you lose.", &[]),
            Say("So, keep doing that. And keep your crosshair at head height on the way there.", &[]),
            Say("One thing for next time. When you've found a spot that works, use it once, then find another.", &[]),
            Say("Next time, look at the clock before each fight. It often tells you whether you need it.", &[]),
            Say("A small one for next time. Listen for one second before you turn a corner.", &[]),
        ],
    }
}
