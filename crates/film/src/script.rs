//! Writes what the voice says.
//!
//! Every sentence comes from a [`Say`]: words with slots for facts. A
//! [`Fact`] is its words together with the [`Claim`]s that make it true, and a
//! template can only be used when every fact it names is there, so a sentence
//! always carries the claims of all it says. What a template states outside
//! its slots is named in `needs`. Opinions name no facts and are worded as
//! opinions. Which templates are used follows from the match, so the same
//! match always gives the same film and another one sounds different.

use std::collections::{BTreeMap, HashSet};

use cs2_analysis::replay::{BombAction, Clock, Side};

use crate::claim::{Claim, UNITS_PER_METRE};
use crate::pick::{self, Act, Beat, Best, CLEARLY_AVOIDABLE, Mistake, Moments, Reason};
use crate::plan::{Line, Part};
use crate::take::{Pose, Take};
use crate::words;
use crate::world::{length, sub};

/// What the whole film says at most, in words: a minute with air in it.
pub const MOST_WORDS: usize = 142;
/// Beats closer together than this are told in one breath.
const ONE_BREATH_SECONDS: f32 = 3.5;
/// So many groups of beats are told; the ones that moved least are only shown.
const MOST_GROUPS: usize = 3;

/// Something true, in words, and what makes it true.
#[derive(Debug, Clone)]
struct Fact {
    text: String,
    spoken: String,
    claims: Vec<Claim>,
}

#[derive(Debug, Clone, Default)]
struct Facts(BTreeMap<&'static str, Fact>);

impl Facts {
    fn add(&mut self, name: &'static str, text: impl Into<String>, claims: Vec<Claim>) {
        let text = text.into();
        self.add_spoken(name, text.clone(), text, claims);
    }

    fn add_spoken(&mut self, name: &'static str, text: String, spoken: String, claims: Vec<Claim>) {
        debug_assert!(ALL_FACTS.contains(&name), "{name} is not in the list of facts");
        assert!(!claims.is_empty(), "{name} claims nothing");
        self.0.insert(name, Fact { text, spoken, claims });
    }
}

/// A template: words with `{facts}`, and the facts it states without a slot.
#[derive(Debug, Clone, Copy)]
struct Say(&'static str, &'static [&'static str]);

/// The slots of a template, in order.
fn slots(text: &str) -> impl Iterator<Item = &str> {
    text.split('{').skip(1).filter_map(|rest| rest.split('}').next())
}

/// Every fact there can be.
const ALL_FACTS: &[&str] = &[
    // The round.
    "round", "score", "numbers", "place", "chance", "won", "lost", "unlikely", "likely",
    // All the player did in it.
    "kills", "kills_n", "span", "versus", "against", "clutch_won", "health_left",
    // One beat, or a few in one breath.
    "weapon", "victim_place", "metres", "headshot", "headshots", "first_kill", "last_kill", "after", "gap", "avenged", "group", "group_span",
    "planted", "defused", "time_left", "hurt",
    // The mistake.
    "stepped_out", "death", "killer_weapon", "killer_metres", "killer_place", "from_chance", "to_chance", "fell", "untraded", "tied",
    "same_enemy", "damage", "health", "bomb_down", "no_bomb", "clock", "bomb_time", "ahead", "alone", "alone_metres", "two_angles", "enemies_n",
    "unused", "nades", "flash_left", "low", "mates", "running", "knife", "grenade_out", "bomb_out", "blind", "own_flash", "crosshair", "degrees",
];

// The hook: the first thing heard, over the best moment.
const HOOK: &[Say] = &[
    Say("{versus}. Watch what you do here.", &[]),
    Say("One of you, {against} of them. Round won.", &["versus", "clutch_won"]),
    Say("{versus}, {chance} percent. And you win it.", &["clutch_won"]),
    Say("{chance} percent. That's what this round was worth before you got going.", &["unlikely", "kills"]),
    Say("{chance} percent to win. You didn't seem to mind.", &["unlikely", "won"]),
    Say("{kills}, inside {span}. We'll get to the bad part.", &[]),
    Say("{kills} inside {span}. Hold that feeling.", &[]),
    Say("{kills} in one round. Then there's the other round.", &[]),
    Say("{kills}, one round. And I still have a complaint.", &[]),
    Say("I've got one round to praise, and one to talk about.", &[]),
    Say("Good news first. You'll want to enjoy it.", &[]),
    Say("One round I'd frame. One I'd rather discuss.", &[]),
];

const BEST_SETUP: &[Say] = &[
    Say("Round {round}, {score}. {numbers}, and you're {place}.", &[]),
    Say("Round {round}. {numbers}. My numbers give your side {chance} percent.", &[]),
    Say("It's {score}, round {round}. You're {place}, {numbers}.", &[]),
    Say("Round {round}, {score}. You're {place}. Your side's at {chance} percent.", &[]),
    Say("{numbers} in round {round}. You're {place}.", &[]),
    Say("Round {round}, {score}. {numbers}.", &[]),
    Say("Round {round}. {numbers}.", &[]),
];

const KILL: &[Say] = &[
    Say("First kill of the round is yours, {victim_place}. {weapon}, {metres}.", &["first_kill"]),
    Say("You open the round: one down {victim_place}.", &["first_kill"]),
    Say("First blood, and it's yours. {after} now.", &["first_kill"]),
    Say("They'd just dropped your teammate. You answer inside {avenged}.", &[]),
    Say("Your teammate falls. Inside {avenged}, so does the one who did it.", &[]),
    Say("One down {victim_place}. {after}.", &[]),
    Say("You find one {victim_place}. {metres}, headshot.", &["headshot"]),
    Say("Headshot with the {weapon}, {metres} out.", &["headshot"]),
    Say("The {weapon} gets one {victim_place}.", &[]),
    Say("That's one more, at {metres}. {after}.", &["gap"]),
    Say("{gap} later, another one. {after}.", &[]),
    Say("One with the {weapon}, {metres} out. {after}.", &[]),
    Say("You take one down. {after}.", &[]),
];

const LAST_KILL: &[Say] = &[
    Say("One left. And then none.", &["last_kill"]),
    Say("The last one's {victim_place}. The {weapon} settles it.", &["last_kill"]),
    Say("Last one standing, {metres} away. Not for long.", &["last_kill"]),
    Say("And the last one, headshot, {victim_place}.", &["last_kill", "headshot"]),
    Say("{gap} later you get the last one too.", &["last_kill"]),
];

const GROUP: &[Say] = &[
    Say("Then it goes quickly. {group} kills inside {group_span}.", &[]),
    Say("{group} of them, inside {group_span}.", &[]),
    Say("{group} kills, inside {group_span}. {after}.", &[]),
    Say("Blink and you'll miss it. {group} down. {after}.", &[]),
    Say("{group} fall inside {group_span}, and it's {after}.", &[]),
    Say("{group} in a row with the {weapon}. {after}.", &[]),
];

const PLANT: &[Say] = &[
    Say("You get the bomb down. {after}.", &["planted"]),
    Say("And you're the one who plants.", &["planted"]),
    Say("Bomb's down, and you did it yourself, {place}.", &["planted"]),
];

const DEFUSE: &[Say] = &[
    Say("You stick the defuse. {time_left} left on the bomb.", &["defused"]),
    Say("Then the defuse. {time_left} to spare.", &["defused"]),
    Say("You sit on the bomb and finish it, {time_left} left.", &["defused"]),
];

const HURT: &[Say] = &[
    Say("You take {hurt} health off one of them.", &[]),
    Say("One of them walks away {hurt} health lighter. That's you.", &[]),
];

const CLUTCH: &[Say] = &[
    Say("Now it's just you. {versus}.", &[]),
    Say("Your last teammate's gone. {versus}.", &[]),
    Say("Everyone else is dead. {versus}, {chance} percent.", &[]),
    Say("And then you're alone. {versus}.", &[]),
];

const BEST_END: &[Say] = &[
    Say("From {chance} percent to a round won.", &["won"]),
    Say("The round was at {chance} percent. You walk out with it won.", &["won"]),
    Say("{chance} percent when you started. Won when you finished.", &["won"]),
    Say("Round won.", &["won"]),
    Say("That's {kills}, and the round.", &["won"]),
    Say("And the round's yours, with {health_left} health left.", &["won"]),
    Say("They still took the round. {kills} from you, though.", &["lost"]),
    Say("The round got away. What you did in it still counts.", &["lost"]),
];

/// Only opinions.
const PRAISE: &[Say] = &[
    Say("I'd watch that one twice.", &[]),
    Say("No notes. Enjoy that, it won't last.", &[]),
    Say("If you show your friends one round, show them this one.", &[]),
    Say("More of that and I'm out of a job.", &[]),
    Say("I tried to find something to moan about. Nothing.", &[]),
    Say("I'd have been happy with half of it.", &[]),
    Say("Lovely. Moving on before you get used to it.", &[]),
    Say("That's the player I want every round.", &[]),
    Say("I may have smiled. Don't tell anyone.", &[]),
];

const MISTAKE_SETUP: &[Say] = &[
    Say("Now the expensive one. Round {round}, {numbers}.", &[]),
    Say("Right. Round {round}. {numbers}, you're {place}.", &[]),
    Say("Then there's round {round}. {score}, {numbers}.", &[]),
    Say("Now, round {round}. You knew this was coming. {numbers}.", &[]),
    Say("Deep breath. Round {round}, {score}. {numbers}.", &[]),
    Say("Which brings me to round {round}. {numbers}, you're {place}.", &[]),
    Say("Same player, round {round}. {numbers}.", &[]),
];

/// What they did, said over the moment before it goes wrong.
fn choice(reason: &Reason) -> &'static [Say] {
    match reason {
        Reason::SameEnemy { .. } => &[
            Say("Stop there. This enemy already took {damage} health off you. You're on {health}, and you step out to them again.", &["same_enemy", "stepped_out"]),
            Say("Look. {damage} damage from this very enemy, seconds ago. And you step out to the same one.", &["same_enemy", "stepped_out"]),
            Say("You're on {health} health because of this player. So you step out to the same player.", &["same_enemy", "stepped_out", "damage"]),
        ],
        Reason::TimeWasTheirs => &[
            Say("Stop there. The bomb's down, {bomb_time} left on it. They have to come to you. You step out anyway.", &["bomb_down", "stepped_out"]),
            Say("The bomb's down. The clock is on your side. And you go looking for them.", &["bomb_down", "stepped_out"]),
            Say("Pause. The bomb's planted and ticking. You can let them come. You step out.", &["bomb_down", "stepped_out"]),
            Say("{clock} on the clock, no bomb down. They have to hurry. You step out first.", &["no_bomb", "stepped_out"]),
            Say("Pause. No bomb down, {clock} left. Time's on your side, and you step out.", &["no_bomb", "stepped_out"]),
        ],
        Reason::Ahead => &[
            Say("Stop there. You're ahead, {ahead}. They need something to happen. You step out and offer it.", &["stepped_out"]),
            Say("{ahead}. You're up. No hurry at all. And you step out.", &["stepped_out"]),
            Say("You're {ahead} up. I'd be bored on purpose here. You step out.", &["stepped_out"]),
        ],
        Reason::Alone { .. } => &[
            Say("Stop there. Your nearest teammate is {alone_metres} away. You step out on your own.", &["stepped_out"]),
            Say("Look at the gap. {alone_metres} to your nearest teammate, and you step out.", &["stepped_out"]),
            Say("Before you step out, check who's with you. Nearest teammate: {alone_metres} away.", &["stepped_out"]),
            Say("Stop there. {alone_metres} to your nearest teammate. That's a long way to run for a trade.", &["alone"]),
            Say("Look around you. The nearest teammate is {alone_metres} away.", &["alone"]),
        ],
        Reason::TwoAngles { .. } => &[
            Say("Stop there. You step out, and count who has a line to you. {enemies_n} of them.", &["stepped_out", "two_angles"]),
            Say("You step out, and {enemies_n} enemies can see you at once.", &["stepped_out", "two_angles"]),
            Say("One step out, and you're in view of {enemies_n} enemies together.", &["stepped_out", "two_angles"]),
        ],
        Reason::Unused => &[
            Say("Look at what you're carrying: {nades}. All of it stays with you.", &["unused"]),
            Say("Stop there. You've got {nades}. None of it gets thrown.", &["unused"]),
            Say("Check your pockets. {nades}. Remember that in a second.", &["unused"]),
            Say("You've got {nades} on you, and you step out without any of it.", &["unused", "stepped_out"]),
        ],
        Reason::Low { .. } => &[
            Say("Stop there. You're on {health} health, with {mates} still alive. And you're the one stepping out.", &["low", "stepped_out"]),
            Say("{health} health. {mates} still up. I'd let somebody else go first. You step out.", &["low", "stepped_out"]),
        ],
        Reason::Running { .. } => &[
            Say("Stop there. That's your first shot, and you're still running.", &["running"]),
            Say("Watch your feet, not your crosshair. You fire on the run.", &["running"]),
            Say("First shot of the fight. Your legs haven't stopped yet.", &["running"]),
        ],
        Reason::NoGun { weapon } if *weapon == "c4" => &[
            Say("Stop there. It's the bomb in your hands, not a gun.", &["bomb_out"]),
            Say("Look at your hands. That's the bomb. It doesn't shoot.", &["bomb_out"]),
        ],
        Reason::NoGun { weapon } if cs2_analysis::weapons::kind(weapon) == cs2_analysis::weapons::Kind::Knife => &[
            Say("Stop there. What's in your hand? A knife.", &["knife"]),
            Say("Look at your hands. Knife out. The gun's still on your back.", &["knife"]),
            Say("Pause. You meet this one knife in hand.", &["knife"]),
        ],
        Reason::NoGun { .. } => &[
            Say("Stop there. You're holding a grenade, not a gun.", &["grenade_out"]),
            Say("Look at your hands. A grenade. The gun's put away.", &["grenade_out"]),
        ],
        Reason::Blind { .. } => &[
            Say("Stop there. You're blind, and that's your own flash. You keep moving.", &["blind", "own_flash"]),
            Say("Stop there. You're blind, and you keep moving anyway.", &["blind"]),
            Say("White screen. You can't see a thing, and you're still walking.", &["blind"]),
        ],
        Reason::CrosshairOff { .. } => &[
            Say("Stop there. They're in view, and your crosshair's about {degrees} degrees away.", &["crosshair"]),
            Say("Look where your crosshair is when they show. About {degrees} degrees off.", &["crosshair"]),
        ],
    }
}

/// A second thing to point at, in a few words.
fn also(reason: &Reason) -> &'static [Say] {
    match reason {
        Reason::Alone { .. } => &[
            Say("Nearest teammate: {alone_metres} away.", &[]),
            Say("And your nearest teammate is {alone_metres} off.", &[]),
        ],
        Reason::Unused => &[
            Say("With {nades} still on you.", &["unused"]),
            Say("And {nades} never got thrown.", &["unused"]),
            Say("{nades}, all unused.", &["unused"]),
        ],
        Reason::Low { .. } => &[Say("On {health} health, too.", &["low"])],
        Reason::Running { .. } => &[Say("And you fire on the run.", &["running"]), Say("Your first shot goes off while you're still running.", &["running"])],
        Reason::TwoAngles { .. } => &[Say("And {enemies_n} of them can see you.", &["two_angles"])],
        Reason::Ahead => &[Say("And you were ahead, {ahead}.", &[])],
        Reason::CrosshairOff { .. } => &[Say("Your crosshair's about {degrees} degrees off, too.", &["crosshair"])],
        Reason::SameEnemy { .. } => &[Say("The same enemy who'd already hit you for {damage}.", &["same_enemy"])],
        _ => &[],
    }
}

const FAIR: &[Say] = &[
    Say("This is the death that cost you most, and I can't be too hard on you for it.", &["death"]),
    Say("I looked for something worse. This is the one, and it's a small thing.", &["death"]),
    Say("I won't call this a blunder. It's just the one that stung.", &["death"]),
];

const DEATH: &[Say] = &[
    Say("{killer_metres}, {killer_weapon}. Down you go.", &["death"]),
    Say("The {killer_weapon} gets you from {killer_metres}.", &["death"]),
    Say("One {killer_weapon} {killer_place}, and that's you done.", &["death"]),
    Say("And that's you, dead {place}.", &["death"]),
    Say("The {killer_weapon} was waiting for no one in particular. It got you.", &["death"]),
    Say("The {killer_weapon} takes you, and nobody trades it back.", &["death", "untraded"]),
];

const COST: &[Say] = &[
    Say("Your side goes from {from_chance} percent to {to_chance}.", &["fell"]),
    Say("That's {from_chance} percent turning into {to_chance}.", &["fell"]),
    Say("{from_chance} percent before it. {to_chance} after.", &["fell"]),
    Say("The round was at {from_chance} percent. Now it's {to_chance}. And they take it.", &["fell", "lost"]),
    Say("{from_chance} percent becomes {to_chance}, and the round goes with it.", &["fell", "lost"]),
    Say("Round lost.", &["lost"]),
    Say("Your team still won it. I'd not make a habit of that.", &["won"]),
];

/// Only opinions.
fn verdict(reason: Option<&Reason>) -> &'static [Say] {
    match reason {
        Some(Reason::SameEnemy { .. }) => &[Say("I'd have let that one go.", &[]), Say("I admire the grudge. I'd have moved.", &[])],
        Some(Reason::TimeWasTheirs) => &[Say("I'd have sat still and been rude about it.", &[]), Say("I'd have made them come and get me.", &[])],
        Some(Reason::Ahead) => &[Say("I'd have waited.", &[]), Say("I'd have held, and let them get nervous.", &[])],
        Some(Reason::Alone { .. }) => &[Say("I'd have waited for company.", &[]), Say("Brave. I'd have taken a friend.", &[])],
        Some(Reason::TwoAngles { .. }) => &[Say("I'd have picked one of those fights, not both.", &[]), Say("I'd have taken them one at a time.", &[])],
        Some(Reason::Unused) => &[Say("I'd have spent it. You can't take it with you.", &[]), Say("I'd have used one of those first.", &[])],
        Some(Reason::Low { .. }) => &[Say("I'd have gone second.", &[]), Say("I'd have watched someone else's back there.", &[])],
        Some(Reason::Running { .. }) => &[Say("I'd have taken the half second.", &[]), Say("I'd have stopped first.", &[])],
        Some(Reason::NoGun { .. }) => &[Say("I'd have had the gun up a corner earlier.", &[]), Say("I'd have switched sooner.", &[])],
        Some(Reason::Blind { .. }) => &[Say("I'd have sat that one out.", &[]), Say("I'd have backed off until I could see.", &[])],
        Some(Reason::CrosshairOff { .. }) => &[Say("I'd have aimed at the corner before I went.", &[]), Say("I'd have made that aim ready first.", &[])],
        None => &[Say("I'd probably have done the same.", &[])],
    }
}

/// The one thing to do next time. Only advice.
fn next(reason: Option<&Reason>) -> &'static [Say] {
    match reason {
        Some(Reason::SameEnemy { .. }) => &[
            Say("So, next time: hit once, move once. Never the same fight from the same spot.", &[]),
            Say("One thing for next time. Somebody hurts you, change your angle before you go again.", &[]),
        ],
        Some(Reason::TimeWasTheirs) => &[
            Say("One thing for next time. When the clock's on your side, pick a corner, and stay in it.", &[]),
            Say("So, next time the clock's yours, do nothing. Do it really well.", &[]),
        ],
        Some(Reason::Ahead) => &[
            Say("Next time you're up on players, hold your angle and make them take the risk.", &[]),
            Say("One thing for next time. Ahead on players? Then stay with one of them.", &[]),
        ],
        Some(Reason::Alone { .. }) => &[
            Say("One thing for next time. Before you step out, find your nearest teammate. Too far? Wait.", &[]),
            Say("So, next time, count to three and let a teammate catch up. Then go together.", &[]),
        ],
        Some(Reason::TwoAngles { .. }) => &[
            Say("Next time, step out so only one of them can see you. Then do the next one.", &[]),
            Say("One thing for next time. One corner, one enemy, one fight.", &[]),
        ],
        Some(Reason::Unused) => &[
            Say("One thing for next time. Before you take the fight, throw something at it.", &[]),
            Say("So, next time: grenade first, fight second.", &[]),
        ],
        Some(Reason::Low { .. }) => &[
            Say("Next time you're that low, be the second one out. Let the healthy one go first.", &[]),
            Say("One thing for next time. Low on health? Hold a corner, and let them come.", &[]),
        ],
        Some(Reason::Running { .. }) => &[
            Say("One thing for next time. Stop, then shoot. In that order.", &[]),
            Say("So, next time: tap the opposite key, feel the stop, then fire.", &[]),
        ],
        Some(Reason::NoGun { .. }) => &[
            Say("One thing for next time. Gun out before the corner, not after it.", &[]),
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
        None => &[
            Say("So nothing dramatic for next time. After every kill, move a step before you look again.", &[]),
            Say("One small thing for next time. When a fight's done, reload behind something, then look.", &[]),
        ],
    }
}

const SIGN_OFF: &[Say] = &[
    Say("Go on. Queue up.", &[]),
    Say("That's it. See you after the next one.", &[]),
    Say("Do that, and I'll have to find a new complaint.", &[]),
    Say("That's all. Good game.", &[]),
    Say("One habit. I'll be watching.", &[]),
    Say("Simple. Annoying, but simple.", &[]),
];

const ENCORE_SETUP: &[Say] = &[
    Say("Now, I went looking for an expensive mistake, and found none worth your time. So: round {round}, {numbers}.", &[]),
    Say("This is where I'd usually complain. I've nothing good enough. Have another one instead: round {round}, {numbers}.", &[]),
];

/// Picks templates: which one follows from the match, none is used twice.
struct Writer {
    state: u64,
    used: HashSet<&'static str>,
}

impl Writer {
    /// Seeded by who it is about and when things happened.
    fn new(moments: &Moments) -> Writer {
        let ticks = moments.takes.iter().flat_map(|t| t.replay.kills.iter().map(|k| k.tick as u64));
        let state = ticks.chain([moments.hero]).fold(0xcbf2_9ce4_8422_2325u64, |hash, n| (hash ^ n).wrapping_mul(0x0100_0000_01b3));
        Writer { state, used: HashSet::new() }
    }

    /// SplitMix64.
    fn random(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.state ^ (self.state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// One of the templates the facts allow, sooner one that says more.
    fn say(&mut self, from: &'static [Say], facts: &Facts) -> Option<Draft> {
        let known = |say: &Say| slots(say.0).chain(say.1.iter().copied()).all(|f| facts.0.contains_key(f));
        let open: Vec<&Say> = from.iter().filter(|s| known(s) && !self.used.contains(s.0)).collect();
        let weight = |s: &Say| 1 + 2 * (slots(s.0).count() + s.1.len()) as u64;
        let total: u64 = open.iter().map(|s| weight(s)).sum();
        let mut at = self.random() % total.max(1);
        let chosen = open.into_iter().find(|s| {
            let here = at < weight(s);
            at = at.saturating_sub(weight(s));
            here
        })?;
        self.used.insert(chosen.0);
        Some(filled(chosen, facts))
    }
}

/// A sentence on its way to becoming a [`Line`].
#[derive(Debug, Clone)]
struct Draft {
    text: String,
    spoken: String,
    claims: Vec<Claim>,
}

fn filled(say: &Say, facts: &Facts) -> Draft {
    let (mut text, mut spoken, mut claims) = (say.0.to_string(), say.0.to_string(), Vec::new());
    for name in slots(say.0).chain(say.1.iter().copied()) {
        let fact = &facts.0[name];
        text = text.replace(&format!("{{{name}}}"), &fact.text);
        spoken = spoken.replace(&format!("{{{name}}}"), &fact.spoken);
        for claim in &fact.claims {
            if !claims.contains(claim) {
                claims.push(claim.clone());
            }
        }
    }
    Draft { text: words::sentences(&text), spoken: words::sentences(&spoken), claims }
}

/// A line and how gladly it is left out when there is too much to say: 0 never.
struct Written {
    line: Line,
    spare: u8,
}

/// The lines of the film, in order. The edit gives them their times.
pub fn write(moments: &Moments) -> Vec<Line> {
    let mut writer = Writer::new(moments);
    let mut out = Vec::new();
    let best = Telling { moments, take: moments.best.take, part: Part::Best };
    best.tell_best(&mut writer, &moments.best, &mut out);
    if let Some(mistake) = &moments.mistake {
        Telling { moments, take: mistake.take, part: Part::Mistake }.tell_mistake(&mut writer, mistake, &mut out);
    } else if let Some(encore) = &moments.encore {
        Telling { moments, take: encore.take, part: Part::Mistake }.tell_encore(&mut writer, encore, &mut out);
    }
    outro(moments, &mut writer, &mut out);
    trimmed(out)
}

fn trimmed(mut lines: Vec<Written>) -> Vec<Line> {
    while lines.iter().map(|l| words::count(&l.line.spoken)).sum::<usize>() > MOST_WORDS {
        let Some(i) = (0..lines.len()).filter(|&i| lines[i].spare > 0).max_by_key(|&i| lines[i].spare) else { break };
        lines.remove(i);
    }
    lines.into_iter().map(|l| l.line).collect()
}

fn outro(moments: &Moments, writer: &mut Writer, out: &mut Vec<Written>) {
    let nothing = Facts::default();
    let reason = moments.mistake.as_ref().and_then(|m| m.reasons.first());
    let take = moments.takes.len() - 1;
    let about = out.iter().rev().find_map(|w| w.line.about);
    for (says, spare) in [(next(reason), 0), (SIGN_OFF, 3)] {
        if let Some(draft) = writer.say(says, &nothing) {
            out.push(Written { line: line(Part::Outro, take, about, draft), spare });
        }
    }
}

fn line(part: Part, take: usize, about: Option<i32>, draft: Draft) -> Line {
    Line { part_of: Some(part), take, text: draft.text, spoken: draft.spoken, about, claims: draft.claims, ..Default::default() }
}

/// One round being told.
struct Telling<'a> {
    moments: &'a Moments,
    take: usize,
    part: Part,
}

/// "ceil" for "inside three seconds": true however close it was.
fn whole_seconds(from: i32, to: i32, tickrate: f32) -> (usize, f32) {
    let seconds = (to - from) as f32 / tickrate;
    (seconds.ceil().max(1.0) as usize, seconds)
}

impl<'a> Telling<'a> {
    fn take(&self) -> &'a Take {
        &self.moments.takes[self.take]
    }

    fn me(&self) -> u8 {
        self.take().replay.player_index(self.moments.hero).expect("the hero plays in the rounds shown")
    }

    fn id(&self, player: u8) -> u64 {
        self.take().replay.players[usize::from(player)].steamid
    }

    fn side(&self) -> Side {
        pick::side_of(&self.take().replay, self.me())
    }

    fn pose(&self, player: u8, tick: i32) -> Option<Pose> {
        self.take().pose_at(player, tick.into())
    }

    fn numbers(&self, tick: i32) -> (String, Claim) {
        let (own, enemies) = pick::alive(&self.take().replay, self.me(), tick);
        (format!("{} against {}", words::number(own), words::number(enemies)), Claim::Alive { tick, player: self.moments.hero, own, enemies })
    }

    fn place(&self, player: u8, tick: i32) -> Option<(String, Claim)> {
        let pose = self.pose(player, tick)?;
        let place = self.take().place_of(&pose)?;
        let called = words::place(&self.take().replay.map, place)?;
        Some((called.clone(), Claim::At { tick, player: self.id(player), place: place.to_string(), called }))
    }

    /// The hero's side's chance, asked at the last frame up to `tick`.
    fn chance(&self, tick: i32) -> (f64, Claim) {
        let replay = &self.take().replay;
        let chance = pick::chance(replay, self.side(), tick);
        (chance, Claim::WinChance { round: replay.round, tick, player: self.moments.hero, chance })
    }

    fn metres(&self, a: u8, b: u8, tick: i32) -> Option<(String, Claim)> {
        let units = length(sub(self.pose(a, tick)?.at, self.pose(b, tick)?.at));
        let metres = (units / UNITS_PER_METRE).round() as usize;
        let text = words::counted(metres.max(1), "metre");
        (metres >= 2).then_some((text, Claim::Distance { tick, a: self.id(a), b: self.id(b), units }))
    }

    fn add_weapon(facts: &mut Facts, name: &'static str, short: &str, claim: Claim) {
        if let Some((text, spoken)) = words::weapon(short) {
            facts.add_spoken(name, text.to_string(), spoken.to_string(), vec![claim]);
        }
    }

    fn killed(&self, kill: usize) -> Claim {
        let replay = &self.take().replay;
        let kill = &replay.kills[kill];
        Claim::Killed {
            round: replay.round,
            tick: kill.tick,
            killer: kill.killer.map_or(0, |k| self.id(k)),
            victim: self.id(kill.victim),
            weapon: cs2_analysis::weapons::short_name(&kill.weapon).to_string(),
            headshot: kill.headshot,
        }
    }

    /// What is true of the round as it stands at `tick`.
    fn round_facts(&self, tick: i32) -> Facts {
        let replay = &self.take().replay;
        let hero = self.moments.hero;
        let mut facts = Facts::default();
        let (own, other) = self.moments.scores[self.take];
        let score = Claim::Score { round: replay.round, player: hero, own, other };
        facts.add("round", words::number(replay.round as usize), vec![score.clone()]);
        if own + other > 0 {
            let (high, low) = (words::number(own.max(other)), words::number(own.min(other)).replace("zero", "nothing"));
            let text = match own.cmp(&other) {
                std::cmp::Ordering::Equal => format!("{high} all"),
                std::cmp::Ordering::Greater => format!("up {high} to {low}"),
                std::cmp::Ordering::Less => format!("down {high} to {low}"),
            };
            facts.add("score", text, vec![score]);
        }
        let (numbers, alive) = self.numbers(tick);
        facts.add("numbers", numbers, vec![alive]);
        if let Some((place, at)) = self.place(self.me(), tick) {
            facts.add("place", place, vec![at]);
        }
        if let Some(winner) = replay.winner {
            let won = winner == self.side();
            let claim = Claim::RoundWon { round: replay.round, winner: winner.short().into(), player: hero, won };
            facts.add(if won { "won" } else { "lost" }, "", vec![claim]);
        }
        facts
    }

    fn add_chance(&self, facts: &mut Facts, tick: i32) {
        let (chance, claim) = self.chance(tick);
        facts.add("chance", words::percent(chance), vec![claim.clone()]);
        facts.add(if chance < 0.35 { "unlikely" } else { "likely" }, "", vec![claim]);
        if chance >= 0.35 {
            facts.0.remove("unlikely");
        }
    }

    /// Everything the hero did in the stretch, for the hook and the end.
    fn sum(&self, best: &Best, facts: &mut Facts) {
        let replay = &self.take().replay;
        let kills: Vec<i32> = best.beats.iter().filter(|b| matches!(b.act, Act::Kill(_))).map(|b| b.tick).collect();
        let [first, .., last] = kills[..] else { return };
        let count = kills.len();
        let claim = Claim::KillsBetween { player: self.moments.hero, from: first, to: last, count };
        facts.add("kills", words::counted(count, "kill"), vec![claim.clone()]);
        facts.add("kills_n", words::number(count), vec![claim]);
        let (whole, seconds) = whole_seconds(first, last, replay.tickrate);
        if whole <= 5 * count {
            facts.add("span", words::counted(whole, "second"), vec![Claim::Seconds { from: first, to: last, seconds }]);
        }
    }

    fn add_clutch(&self, best: &Best, facts: &mut Facts) {
        let Some(clutch) = best.clutch else { return };
        let (numbers, claim) = self.numbers(clutch.tick);
        facts.add("versus", numbers, vec![claim.clone()]);
        facts.add("against", words::number(clutch.against), vec![claim.clone()]);
        if let Some(won) = facts.0.get("won").cloned() {
            facts.add("clutch_won", "", [vec![claim], won.claims].concat());
        }
    }

    fn push(&self, out: &mut Vec<Written>, part: Part, about: i32, spare: u8, draft: Option<Draft>) {
        out.extend(draft.map(|draft| Written { line: line(part, self.take, Some(about), draft), spare }));
    }

    fn tell_best(&self, writer: &mut Writer, best: &Best, out: &mut Vec<Written>) {
        let first = best.beats[0].tick;
        // At the clutch the chance is the one they were left with.
        let start = best.clutch.map_or(first, |c| c.tick.min(first));
        let before = match best.clutch {
            Some(c) => pick::around(&self.take().replay, c.tick).1,
            None => pick::around(&self.take().replay, start).0,
        };
        let mut hook = self.round_facts(best.from);
        self.sum(best, &mut hook);
        self.add_clutch(best, &mut hook);
        self.add_chance(&mut hook, before);
        let loudest = best.beats.iter().max_by(|a, b| (a.after - a.before).total_cmp(&(b.after - b.before))).map_or(first, |b| b.tick);
        self.push(out, Part::Hook, loudest, 0, writer.say(HOOK, &hook));

        let mut setup = self.round_facts(best.from);
        self.add_chance(&mut setup, best.from);
        self.push(out, self.part, best.from, 0, writer.say(BEST_SETUP, &setup));
        self.tell_beats(writer, best, out);
        self.end_best(writer, best, hook, out);
        self.push(out, self.part, best.to, 2, writer.say(PRAISE, &Facts::default()));
    }

    fn tell_encore(&self, writer: &mut Writer, best: &Best, out: &mut Vec<Written>) {
        self.push(out, self.part, best.from, 0, writer.say(ENCORE_SETUP, &self.round_facts(best.from)));
        self.tell_beats(writer, best, out);
        let mut facts = self.round_facts(best.from);
        self.sum(best, &mut facts);
        self.add_chance(&mut facts, pick::around(&self.take().replay, best.beats[0].tick).0);
        self.end_best(writer, best, facts, out);
    }

    /// How the round ended, after what the player did.
    fn end_best(&self, writer: &mut Writer, best: &Best, mut facts: Facts, out: &mut Vec<Written>) {
        if facts.0.contains_key("likely") {
            // "From about eighty percent" is not much of a story.
            facts.0.remove("chance");
        }
        let end = self.take().replay.end_tick;
        if let Some(pose) = self.pose(self.me(), end).filter(|p| p.health <= 40) {
            let claim = Claim::Health { tick: end, player: self.moments.hero, health: pose.health };
            facts.add("health_left", words::number(pose.health as usize), vec![claim]);
        }
        self.push(out, self.part, best.beats.last().map_or(best.to, |b| b.tick), 1, writer.say(BEST_END, &facts));
    }

    /// The beats, told in groups, and the moment they were left alone.
    fn tell_beats(&self, writer: &mut Writer, best: &Best, out: &mut Vec<Written>) {
        let breath = (ONE_BREATH_SECONDS * self.take().replay.tickrate) as i32;
        let mut groups: Vec<&[Beat]> = best.beats.chunk_by(|a, b| {
            let alone_between = best.clutch.is_some_and(|c| a.tick < c.tick && c.tick <= b.tick);
            let kills = matches!((&a.act, &b.act), (Act::Kill(_), Act::Kill(_)));
            kills && !alone_between && b.tick - a.tick <= breath
        }).collect();
        let moved = |g: &&[Beat]| g.iter().map(|b| (b.after - b.before).max(0.0)).sum::<f64>();
        let last = best.beats.last().map(|b| b.tick);
        while groups.len() > MOST_GROUPS {
            // The last is how it ends: it stays.
            let least = groups.iter().enumerate().filter(|(_, g)| g.last().map(|b| b.tick) != last).min_by(|a, b| moved(a.1).total_cmp(&moved(b.1)));
            let Some((least, _)) = least else { break };
            groups.remove(least);
        }
        let mut clutch = best.clutch;
        for group in groups {
            if let Some(alone) = clutch.take_if(|c| c.tick <= group[0].tick) {
                self.tell_clutch(writer, best, alone.tick, out);
            }
            let (says, facts) = self.group(best, group);
            // Without the special case, the plain one.
            let draft = writer.say(says, &facts).or_else(|| writer.say(KILL, &facts));
            self.push(out, self.part, group[0].tick, 0, draft);
        }
    }

    fn tell_clutch(&self, writer: &mut Writer, best: &Best, tick: i32, out: &mut Vec<Written>) {
        let mut facts = self.round_facts(tick);
        self.add_clutch(best, &mut facts);
        self.add_chance(&mut facts, pick::around(&self.take().replay, tick).1);
        self.push(out, self.part, tick, 0, writer.say(CLUTCH, &facts));
    }

    /// What there is to say about a few beats in one breath, and where from.
    fn group(&self, best: &Best, group: &[Beat]) -> (&'static [Say], Facts) {
        let replay = &self.take().replay;
        let (first, last) = (&group[0], &group[group.len() - 1]);
        let mut facts = Facts::default();
        let (after, claim) = self.numbers(last.tick);
        if claim_enemies(&claim) > 0 {
            facts.add("after", after, vec![claim]);
        }
        let earlier = best.beats.iter().rev().find(|b| b.tick < first.tick);
        if let Some(earlier) = earlier.filter(|b| matches!(b.act, Act::Kill(_))) {
            let seconds = (first.tick - earlier.tick) as f32 / replay.tickrate;
            let whole = seconds.round() as usize;
            if (2..=20).contains(&whole) {
                facts.add("gap", words::counted(whole, "second"), vec![Claim::Seconds { from: earlier.tick, to: first.tick, seconds }]);
            }
        }
        match first.act {
            Act::Plant => {
                let planted = Claim::Planted { round: replay.round, tick: first.tick, player: self.moments.hero };
                facts.add("planted", "", vec![planted]);
                if let Some((place, at)) = self.place(self.me(), first.tick) {
                    facts.add("place", place, vec![at]);
                }
                (PLANT, facts)
            }
            Act::Defuse => {
                facts.add("defused", "", vec![Claim::Defused { round: replay.round, tick: first.tick, player: self.moments.hero }]);
                self.add_bomb_time(&mut facts, "time_left", first.tick);
                (DEFUSE, facts)
            }
            Act::Hurt { who, from, damage } => {
                let claim = Claim::Damage { by: self.moments.hero, who: self.id(who), from, to: first.tick, damage };
                facts.add("hurt", words::number(damage as usize), vec![claim]);
                (HURT, facts)
            }
            Act::Kill(kill) if group.len() == 1 => {
                self.add_kill(&mut facts, kill);
                (if facts.0.contains_key("last_kill") { LAST_KILL } else { KILL }, facts)
            }
            Act::Kill(_) => {
                self.add_group(&mut facts, group);
                (GROUP, facts)
            }
        }
    }

    fn add_bomb_time(&self, facts: &mut Facts, name: &'static str, tick: i32) {
        if let Clock::Bomb(seconds) = self.take().replay.clock_at(tick.into())
            && seconds >= 1.0
        {
            // Rounded down, as the game shows it.
            let text = words::counted(seconds as usize, "second");
            facts.add(name, text, vec![Claim::TimeLeft { tick, on_bomb: true, seconds }]);
        }
    }

    fn add_kill(&self, facts: &mut Facts, index: usize) {
        let replay = &self.take().replay;
        let kill = &replay.kills[index];
        let killed = self.killed(index);
        Telling::add_weapon(facts, "weapon", &kill.weapon, killed.clone());
        if kill.headshot {
            facts.add("headshot", "", vec![killed.clone()]);
        }
        if let Some((place, at)) = self.place(kill.victim, kill.tick - 1) {
            facts.add("victim_place", place, vec![killed.clone(), at]);
        }
        if let Some((metres, distance)) = self.metres(self.me(), kill.victim, kill.tick - 1) {
            facts.add("metres", metres, vec![killed.clone(), distance]);
        }
        if replay.kills.iter().map(|k| k.tick).min() == Some(kill.tick) {
            facts.add("first_kill", "", vec![killed.clone(), Claim::FirstKill { round: replay.round, tick: kill.tick }]);
        }
        let (_, claim) = self.numbers(kill.tick);
        if claim_enemies(&claim) == 0 {
            facts.add("last_kill", "", vec![killed.clone(), claim]);
        }
        let avenged = replay.kills.iter().enumerate().rfind(|(_, k)| {
            k.killer == Some(kill.victim) && k.tick < kill.tick && pick::side_of(replay, k.victim) == self.side()
        });
        if let Some((i, dropped)) = avenged {
            let (whole, seconds) = whole_seconds(dropped.tick, kill.tick, replay.tickrate);
            if whole <= 3 {
                let took = Claim::Seconds { from: dropped.tick, to: kill.tick, seconds };
                facts.add("avenged", words::counted(whole, "second"), vec![self.killed(i), killed, took]);
            }
        }
        // Said where a single kill has nothing better to offer.
        if !facts.0.contains_key("weapon") {
            facts.0.remove("gap");
        }
    }

    fn add_group(&self, facts: &mut Facts, group: &[Beat]) {
        let replay = &self.take().replay;
        let kills: Vec<usize> = group.iter().filter_map(|b| if let Act::Kill(i) = b.act { Some(i) } else { None }).collect();
        let claims: Vec<Claim> = kills.iter().map(|&i| self.killed(i)).collect();
        let (from, to) = (group[0].tick, group[group.len() - 1].tick);
        let (whole, seconds) = whole_seconds(from, to, replay.tickrate);
        let count = Claim::KillsBetween { player: self.moments.hero, from, to, count: kills.len() };
        facts.add("group", words::number(kills.len()), [claims.clone(), vec![count]].concat());
        facts.add("group_span", words::counted(whole, "second"), vec![Claim::Seconds { from, to, seconds }]);
        let weapon = cs2_analysis::weapons::short_name(&replay.kills[kills[0]].weapon);
        let same = kills.iter().all(|&i| cs2_analysis::weapons::short_name(&replay.kills[i].weapon) == weapon);
        if same && let Some((text, spoken)) = words::weapon(weapon) {
            facts.add_spoken("weapon", text.into(), spoken.into(), claims);
        }
    }

    fn tell_mistake(&self, writer: &mut Writer, m: &Mistake, out: &mut Vec<Written>) {
        self.push(out, self.part, m.from, 0, writer.say(MISTAKE_SETUP, &self.round_facts(m.from)));
        let facts = self.mistake_facts(m);
        let fair = m.avoidable < CLEARLY_AVOIDABLE;
        let mut said = 0;
        if fair {
            self.push(out, self.part, m.choice, 0, writer.say(FAIR, &facts));
        } else if let Some(reason) = m.reasons.first() {
            self.push(out, self.part, self.about(m, reason), 0, writer.say(choice(reason), &facts));
            said = 1;
        }
        let second = m.reasons.get(said).filter(|r| !also(r).is_empty());
        let after_death = second.is_some_and(|r| self.about(m, r) >= m.death);
        let extra = second.and_then(|r| writer.say(also(r), &facts));
        let death = writer.say(DEATH, &facts);
        let extra_about = second.map_or(m.death, |r| self.about(m, r)).max(m.choice);
        if after_death {
            self.push(out, self.part, m.death, 0, death);
            self.push(out, self.part, m.death, 2, extra);
        } else {
            self.push(out, self.part, extra_about, 2, extra);
            self.push(out, self.part, m.death, 0, death);
        }
        self.push(out, self.part, m.death, 0, writer.say(COST, &facts));
        let judged = if fair { None } else { m.reasons.first() };
        self.push(out, self.part, m.death, 1, writer.say(verdict(judged), &Facts::default()));
    }

    /// The tick at which a reason can be seen.
    fn about(&self, m: &Mistake, reason: &Reason) -> i32 {
        match reason {
            Reason::Running { shot, .. } => *shot,
            Reason::TwoAngles { .. } => m.contact.map_or(m.choice, |c| pick::two_angles_tick(c, m.death, self.take().replay.tickrate)),
            Reason::CrosshairOff { .. } => m.contact.unwrap_or(m.choice),
            Reason::Blind { .. } | Reason::NoGun { .. } => m.death - 1,
            _ => m.choice,
        }
    }

    fn mistake_facts(&self, m: &Mistake) -> Facts {
        let replay = &self.take().replay;
        let (me, hero) = (self.me(), self.moments.hero);
        let mut facts = self.round_facts(m.death - 1);
        let kill = &replay.kills[m.kill];
        let killer = kill.killer.expect("a mistake has a killer");
        let killed = self.killed(m.kill);
        facts.add("death", "", vec![killed.clone()]);
        Telling::add_weapon(&mut facts, "killer_weapon", &kill.weapon, killed.clone());
        if let Some((metres, distance)) = self.metres(me, killer, m.death - 1) {
            facts.add("killer_metres", metres, vec![killed.clone(), distance]);
        }
        if let Some((place, at)) = self.place(killer, m.death - 1) {
            facts.add("killer_place", place, vec![killed.clone(), at]);
        }
        let (before, after) = pick::around(replay, m.death);
        let ((from, from_claim), (to, to_claim)) = (self.chance(before), self.chance(after));
        if words::percent(from) != words::percent(to) && from > to {
            facts.add("from_chance", words::percent(from), vec![from_claim.clone()]);
            facts.add("to_chance", words::percent(to), vec![to_claim.clone()]);
            facts.add("fell", "", vec![from_claim, to_claim]);
        }
        if !pick::traded(replay, killer, self.side(), m.death) {
            let claim = Claim::NotTraded { tick: m.death, victim: hero, killer: self.id(killer), seconds: pick::TRADE_SECONDS };
            facts.add("untraded", "", vec![claim]);
        }
        if let Some(contact) = m.contact.filter(|_| m.stepped_out) {
            let claim = Claim::LineOpened { tick: contact, player: hero, enemy: self.id(killer), stepped_out: true };
            facts.add("stepped_out", "", vec![claim]);
        }
        let (own, enemies) = pick::alive(replay, me, m.choice);
        if own > 1 {
            let claim = Claim::Alive { tick: m.choice, player: hero, own, enemies };
            facts.add("mates", words::counted(own - 1, "teammate"), vec![claim]);
        }
        for reason in &m.reasons {
            self.add_reason(&mut facts, m, reason);
        }
        facts
    }

    fn add_health(&self, facts: &mut Facts, tick: i32) {
        if let Some(pose) = self.pose(self.me(), tick) {
            let claim = Claim::Health { tick, player: self.moments.hero, health: pose.health };
            facts.add("health", words::number(pose.health as usize), vec![claim]);
        }
    }

    fn add_reason(&self, facts: &mut Facts, m: &Mistake, reason: &Reason) {
        let replay = &self.take().replay;
        let (me, hero) = (self.me(), self.moments.hero);
        match reason {
            Reason::SameEnemy { enemy, hurt_from, hurt_to, damage } => {
                let claim = Claim::Damage { by: self.id(*enemy), who: hero, from: *hurt_from, to: *hurt_to, damage: *damage };
                facts.add("same_enemy", "", vec![claim.clone(), self.killed(m.kill)]);
                facts.add("damage", words::number(*damage as usize), vec![claim]);
                self.add_health(facts, m.choice);
            }
            Reason::TimeWasTheirs => {
                let planted = replay.bomb.iter().find(|b| b.action == BombAction::Planted && b.tick <= m.choice).map(|b| b.tick);
                let claim = Claim::BombDown { tick: m.choice, planted_at: planted };
                facts.add(if planted.is_some() { "bomb_down" } else { "no_bomb" }, "", vec![claim]);
                self.add_bomb_time(facts, "bomb_time", m.choice);
                if let Clock::Round(seconds) = replay.clock_at(m.choice.into()) {
                    let text = words::counted(seconds as usize, "second");
                    facts.add("clock", text, vec![Claim::TimeLeft { tick: m.choice, on_bomb: false, seconds }]);
                }
            }
            Reason::Ahead => {
                let (numbers, claim) = self.numbers(m.choice);
                facts.add("ahead", numbers, vec![claim]);
            }
            Reason::Alone { teammate, units } => {
                let claim = Claim::NearestTeammate { tick: m.choice, player: hero, teammate: self.id(*teammate), units: *units };
                facts.add("alone", "", vec![claim.clone()]);
                facts.add("alone_metres", words::counted((units / UNITS_PER_METRE).round() as usize, "metre"), vec![claim]);
            }
            Reason::TwoAngles { enemies } => {
                let claim = Claim::SeenBy { tick: self.about(m, reason), player: hero, enemies: enemies.iter().map(|&e| self.id(e)).collect() };
                facts.add("two_angles", "", vec![claim.clone()]);
                facts.add("enemies_n", words::number(enemies.len()), vec![claim]);
            }
            Reason::Unused => {
                let tick = m.death - 1;
                let Some(state) = replay.states_at(tick.into()).into_iter().find(|s| s.player == me) else { return };
                let g = state.gear;
                let claim = Claim::Grenades { tick, player: hero, flashes: g.flashes, smokes: g.smokes, hes: g.hes, fires: g.fires };
                facts.add("unused", "", vec![claim.clone(), self.killed(m.kill)]);
                facts.add("nades", words::grenades(g.flashes, g.smokes, g.hes, g.fires), vec![claim]);
            }
            Reason::Low { .. } => {
                self.add_health(facts, m.choice);
                if let Some(health) = facts.0.get("health").cloned() {
                    facts.add("low", "", health.claims);
                }
            }
            Reason::Running { shot, speed } => {
                let weapon = self.pose(me, *shot).and_then(|p| p.weapon).unwrap_or_default().to_string();
                let since = m.contact.map_or(*shot, |c| pick::first_shot_since(c, m.death, replay.tickrate));
                let claims = vec![
                    Claim::FirstShot { tick: *shot, since, player: hero, weapon },
                    Claim::Speed { tick: *shot, player: hero, speed: *speed },
                ];
                facts.add("running", "", claims);
            }
            Reason::NoGun { weapon } => {
                let name = match cs2_analysis::weapons::kind(weapon) {
                    cs2_analysis::weapons::Kind::Knife => "knife",
                    cs2_analysis::weapons::Kind::Grenade(_) => "grenade_out",
                    _ => "bomb_out",
                };
                facts.add(name, "", vec![Claim::Holding { tick: m.death - 1, player: hero, weapon: weapon.to_string() }]);
            }
            Reason::Blind { blind, speed } => {
                let blind = &self.take().blinded[*blind];
                let by = blind.by.map(|b| self.id(b));
                let claims = vec![
                    Claim::Blind { tick: m.death - 1, from: blind.tick, player: hero, by, seconds: blind.seconds },
                    Claim::Speed { tick: m.death - 1, player: hero, speed: *speed },
                ];
                if by == Some(hero) {
                    facts.add("own_flash", "", claims.clone());
                }
                facts.add("blind", "", claims);
            }
            Reason::CrosshairOff { degrees } => {
                let (Some(tick), Some(enemy)) = (m.contact, replay.kills[m.kill].killer) else { return };
                let claim = Claim::CrosshairOff { tick, player: hero, enemy: self.id(enemy), degrees: *degrees };
                facts.add("crosshair", "", vec![claim.clone()]);
                facts.add("degrees", words::number(degrees.round() as usize), vec![claim]);
            }
        }
    }
}

fn claim_enemies(claim: &Claim) -> usize {
    if let Claim::Alive { enemies, .. } = claim { *enemies } else { 0 }
}
