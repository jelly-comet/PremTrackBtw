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
use crate::overlay::Second;
use crate::pick::{self, Act, Beat, Best, CLEARLY_AVOIDABLE, Mistake, Moments, Reason};
use crate::plan::{Line, Part};
use crate::take::{Pose, Take};
use crate::words;
use crate::world::{length, sub};

/// What the whole film says at most, in words: a minute with air in it. More
/// is written than fits, and what can best be spared is left out.
pub const MOST_WORDS: usize = 145;
/// Beats closer together than this are told in one breath.
const ONE_BREATH_SECONDS: f32 = 3.5;
/// A kill that moved the chance by less than this isn't told with numbers.
const WORTH_SAYING: f64 = 0.095;
/// A death in a lost round that moved the chance by this much was expensive.
const EXPENSIVE: f64 = 0.15;
/// A round is won with a kill when it is decided this soon after.
const DECIDED_SECONDS: f32 = 1.0;
/// Only a round that goes on for this long still "takes a while".
const LONG_REST_SECONDS: f32 = 8.0;
/// It takes about this long to say that a kill was made.
const SAID_IN_SECONDS: f32 = 1.5;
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
    "round", "score", "numbers", "place", "chance", "won", "lost", "unlikely", "exploded", "ran_out", "bad_part", "good_too",
    // How it went on after their best moment.
    "decided", "later", "more", "fell_after", "after_all", "got_back", "paid_off", "total", "fell_later", "could_save",
    // All the player did in it.
    "kills", "span", "versus", "against", "clutch_won", "lived", "long_rest", "fell_soon", "many", "health_left",
    // One beat, or a few in one breath.
    "kill", "weapon", "victim_place", "metres", "headshot", "first_kill", "last_kill", "after", "gap", "avenged", "group", "group_span", "group_last", "group_two",
    "planted", "defused", "time_left", "hurt",
    "rise_from", "rise_to", "blind_kill", "own_health",
    // The mistake.
    "stepped_out", "went_looking", "death", "killer_weapon", "killer_metres", "killer_place", "from_chance", "to_chance", "fell", "in_trouble", "expensive", "untraded", "an",
    "same_enemy", "all_theirs", "damage", "health", "bomb_down", "no_bomb", "clock", "bomb_time", "ahead", "up", "pushing", "their_move", "on_the_move", "alone", "nobody_near", "alone_metres", "two_angles", "enemies_n",
    "unused", "nades", "low", "mates", "running", "knife", "grenade_out", "bomb_out", "blind", "own_flash", "crosshair", "degrees",
    // What speaks for them.
    "thrown", "lead", "trade_time", "got_one", "bomb_against", "hurry", "last_alive", "alone_numbers", "flashed", "bomb_lost",
];

// The hook: the first thing heard, over the best moment.
const CLUTCH_HOOK: &[Say] = &[
    Say("{versus}. Watch what you do here.", &["many"]),
    Say("{versus}. Most people would save.", &["clutch_won", "many", "could_save"]),
    Say("One of you, {against} of them. Round won.", &["versus", "clutch_won", "many"]),
    Say("{versus}, {chance} percent. And you win it.", &["clutch_won", "lived", "unlikely"]),
];

const HOOK: &[Say] = &[
    Say("{versus}, everything on you. And you win it.", &["clutch_won", "lived"]),
    Say("This round was at {chance} percent. Then there was you.", &["unlikely", "won"]),
    Say("{chance} percent to win. You didn't seem to mind.", &["unlikely", "won"]),
    Say("My numbers said {chance} percent. My numbers were wrong.", &["unlikely", "won"]),
    Say("{kills} inside {span}. We'll get to the bad part.", &["bad_part"]),
    Say("{kills} inside {span}. Hold that feeling.", &[]),
    Say("{kills} inside {span}. Yes, that was you.", &[]),
    Say("{kills} in one round. Then there's the other round.", &["bad_part"]),
    Say("{kills}, one round. And I still have a complaint.", &["bad_part"]),
    Say("This is the good you. The other one's coming up.", &["bad_part"]),
    Say("I've got one round to praise, and one to talk about.", &["bad_part"]),
    Say("One round I'd frame. One I'd rather discuss.", &["bad_part"]),
    Say("Two rounds. One made me smile. One didn't.", &["bad_part"]),
    Say("I came here to complain. You've made that difficult.", &["good_too"]),
    Say("Two rounds I liked. Don't get used to it.", &["good_too"]),
    Say("No shouting today. Two good ones, and this is the first.", &["good_too"]),
    Say("I've picked two. You come out of both quite well.", &["good_too"]),
    Say("Two rounds, one minute. Try not to look smug.", &["good_too"]),
    Say("You get two compliments today. Here comes the first.", &["good_too"]),
    Say("{kills} inside {span}. And there's another round after it.", &["good_too"]),
    Say("{kills} in one round. I've got a second one, too.", &["good_too"]),
    Say("Two for your scrapbook. This is the first.", &["good_too"]),
    Say("Two rounds I'd show the others. This is the first.", &["good_too"]),
    Say("Good news first. Then we need to talk.", &["bad_part"]),
    Say("First the one you'll want to show people. Then the one you won't.", &["bad_part"]),
    Say("Sit down. One of these is going to feel great.", &["bad_part"]),
    Say("Compliment first. Enjoy it while it lasts.", &["bad_part"]),
    Say("{kills} inside {span}. I watched it twice. For work.", &[]),
    Say("{kills} inside {span}. Then I kept watching, unfortunately.", &["bad_part"]),
    Say("{kills} in one round. Let's enjoy that before I ruin it.", &["bad_part"]),
    Say("{chance} percent, my numbers said. You never read my numbers.", &["unlikely", "won"]),
];

/// Over a best round that isn't much of one. Only opinions.
const SMALL_HOOK: &[Say] = &[
    Say("This one's short on glory. It's long on useful.", &[]),
    Say("Not one for the trophy cabinet. There's still something in here for you.", &[]),
    Say("I won't pretend this was pretty. Stay anyway. It's fixable.", &[]),
    Say("Tough one to film. Easy one to learn from.", &[]),
    Say("No fireworks today. Good. Fireworks teach you nothing.", &[]),
    Say("Quiet game. Those are the ones worth watching back.", &[]),
    Say("I had to dig for this one. It was worth the shovel.", &[]),
];

/// Over the death a film about mistakes opens with. Only opinions.
const BAD_HOOK: &[Say] = &[
    Say("We start with the one that hurts. It gets better.", &[]),
    Say("Bad news first. I've saved something nice for the end.", &[]),
    Say("Medicine first. There's sugar after it.", &[]),
    Say("This one stings. Stay for the round after it.", &[]),
    Say("You asked for honest. We start with this one.", &[]),
    Say("First the one you'd rather forget. Then the one you wouldn't.", &[]),
];

/// The same when two mistakes fill the film.
const TWICE_BAD_HOOK: &[Say] = &[
    Say("Two rounds you'd rather I didn't show. So here they are.", &[]),
    Say("No compliments today. Two rounds, both fixable.", &[]),
    Say("I've picked two. You won't enjoy either. You might enjoy the next match.", &[]),
    Say("Two rounds, two lessons, one minute. Sit up straight.", &[]),
    Say("This isn't the film you send to your friends. It's the useful one.", &[]),
    Say("You asked for honest. I've brought two.", &[]),
];

const BEST_SETUP: &[Say] = &[
    Say("Round {round}, {score}. {numbers}, and you're {place}.", &[]),
    Say("Round {round}. {numbers}. My numbers give your side {chance} percent.", &[]),
    Say("Round {round}, {score}. You're {place}. Your side's at {chance} percent.", &[]),
    Say("Round {round}, {score}. We find you {place}.", &[]),
    Say("The good one first. Round {round}, and you're {place}.", &["bad_part"]),
    Say("{numbers} in round {round}. You're {place}.", &[]),
    Say("Let's start with round {round}. {score}, {numbers}.", &[]),
    Say("The good one first. Round {round}, {score}.", &["bad_part"]),
    Say("Let's start with round {round}.", &[]),
    Say("Round {round}, {score}. Watch closely.", &[]),
];

/// More about the start of the round.
const ALSO_SETUP: &[Say] = &[
    Say("You're on {own_health} health, too.", &[]),
    Say("With {own_health} health. Nobody would blame you for hiding.", &[]),
];

/// How far a kill, or a few of them, moved the round.
const RISE: &[Say] = &[
    Say("That takes your side from {rise_from} percent to {rise_to}.", &[]),
    Say("{rise_from} percent before that. {rise_to} after.", &[]),
    Say("My numbers go from {rise_from} percent to {rise_to}. I had to look twice.", &[]),
    Say("From {rise_from} percent to {rise_to}. That's what it was worth.", &[]),
];

const KILL: &[Say] = &[
    Say("There's a flash still in your eyes, and you get one anyway. {after}.", &["kill", "blind_kill"]),
    Say("Half blind, and you still find one {victim_place}.", &["blind_kill"]),
    Say("First kill of the round is yours, {victim_place}. {weapon}, {metres}.", &["first_kill"]),
    Say("You open the round: one down {victim_place}.", &["first_kill"]),
    Say("First blood, and it's yours. {after} now.", &["first_kill"]),
    Say("They'd just dropped your teammate. You answer inside {avenged}.", &[]),
    Say("Your teammate falls. Inside {avenged}, so does the one who did it.", &[]),
    Say("One down {victim_place}. That makes it {after}.", &[]),
    Say("You find one {victim_place}. {metres}, headshot.", &["headshot"]),
    Say("Headshot with the {weapon}, {metres} out. {after}.", &["headshot"]),
    Say("The {weapon} gets one {victim_place}. {after}.", &[]),
    Say("{gap} later, another one, {victim_place}.", &[]),
    Say("{gap} later, one more. {after} now.", &[]),
    Say("One with the {weapon}, {metres} out. {after}.", &[]),
    // Without the numbers, for when they change too soon.
    Say("One down {victim_place}, {metres} away.", &[]),
    Say("The {weapon} gets one from {metres}.", &[]),
    Say("You find one {victim_place}.", &[]),
    Say("{victim_place}, {metres}. Down they go.", &[]),
    Say("They lose one {victim_place}. That's your {weapon}.", &[]),
    Say("{metres} away, and one less of them.", &[]),
    Say("One with the {weapon}, {victim_place}.", &[]),
    Say("You take one down. {after}.", &["kill"]),
    Say("You take one down.", &["kill"]),
];

/// When their own death comes before anyone could have said it.
const GOING_DOWN: &[Say] = &[
    Say("One down {victim_place}, before they get you.", &["kill", "fell_soon"]),
    Say("You take one down before they get you.", &["kill", "fell_soon"]),
    Say("{group} kills inside {group_span}, before they get you.", &["fell_soon"]),
    Say("{group} down, before they get you.", &["fell_soon"]),
];

const LAST_KILL: &[Say] = &[
    Say("One left. And then none.", &["last_kill"]),
    Say("The last one's {victim_place}. The {weapon} settles it.", &["last_kill"]),
    Say("Last one standing, {metres} away. Not for long.", &["last_kill"]),
    Say("And the last one, headshot, {victim_place}.", &["last_kill", "headshot"]),
    Say("{gap} later you get the last one too.", &["last_kill"]),
    Say("Which leaves one, {victim_place}. Which leaves none.", &["last_kill"]),
];

const GROUP: &[Say] = &[
    Say("Then it goes quickly. {group} kills inside {group_span}.", &[]),
    Say("{group} of them, inside {group_span}. That makes it {after}.", &[]),
    Say("{group} kills, inside {group_span}. {after}.", &[]),
    Say("Then it gets busy. {group} down, and it's {after}.", &[]),
    Say("{group} fall inside {group_span}, and it's {after}.", &[]),
    Say("{group} in a row with the {weapon}. {after}.", &[]),
    Say("Then it goes quickly. {group} down.", &[]),
    Say("{group} left. And then none.", &["group_last"]),
    Say("And the last {group}, inside {group_span}.", &["group_last"]),
    Say("{group} left, and you take them both inside {group_span}.", &["group_last", "group_two"]),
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
    Say("One of them is {hurt} health lighter now. That's you.", &[]),
];

const CLUTCH: &[Say] = &[
    Say("Now it's just you. {versus}.", &[]),
    Say("Your last teammate's gone. {versus}.", &[]),
    Say("Everyone else on your side is gone. {versus}, {chance} percent.", &[]),
    Say("And then you're alone. {versus}.", &[]),
];

const BEST_END: &[Say] = &[
    Say("From {chance} percent to a round won.", &["decided", "unlikely"]),
    Say("This round was at {chance} percent. Your side wins it.", &["won", "unlikely"]),
    Say("{chance} percent, and it still ends up yours.", &["won", "unlikely"]),
    Say("That's {kills}, and the round.", &["decided"]),
    Say("And the round's yours, with {health_left} health left.", &["decided"]),
    Say("Round won. {health_left} health left. Plenty.", &["decided"]),
    Say("And that's the round.", &["decided"]),
    Say("Round to you.", &["decided"]),
    Say("They still took the round. {kills} from you, though.", &["lost"]),
    Say("The round got away. What you did in it still counts.", &["lost"]),
];

/// Won, but only some time after what is shown.
const WON_LATER: &[Say] = &[
    Say("You weren't done, either. {more} more from you, and the round's won.", &["won"]),
    Say("And later you add {more} more. Your side wins it.", &["won"]),
    Say("They do get you before the end. Your team finishes it.", &["won", "fell_later"]),
    Say("You don't see the end of it. Your team does, and it's a win.", &["won", "fell_later"]),
    Say("Your side closes it out {later} later.", &["won"]),
    Say("It takes another {later}. Then the round's won.", &["won"]),
    Say("There's still work to do after that. Your side does it, and wins.", &["won", "long_rest"]),
    Say("The rest takes a while. It still ends up won.", &["won", "long_rest"]),
];

/// How many it was in the end, when the film shows fewer or never said it.
const TOTAL: &[Say] = &[
    Say("By the end, that's {total} from you.", &[]),
    Say("All in all, {total} from you.", &[]),
    Say("I counted {total} from you by the end of it.", &[]),
];

/// The hero dies right after their best moment.
const FELL: &[Say] = &[
    Say("Then somebody gets you back. I'd still sign for that trade.", &["got_back", "paid_off", "kill"]),
    Say("They get you straight after. You'd made them pay first.", &["got_back", "kill"]),
    Say("And then it's your turn to go down. Worth it.", &["got_back", "paid_off", "kill"]),
    Say("You don't get to enjoy it for long. They get you, too.", &["got_back", "kill"]),
    Say("You don't walk away from it yourself. I'll allow it.", &["fell_after"]),
];

/// Or once everything is over, by no enemy's hand.
const FELL_AFTER_ALL: &[Say] = &[
    Say("It's all over by the time you go down. Doesn't count.", &["after_all"]),
    Say("You go down as well, after it's over. I'm not counting that.", &["after_all"]),
];

/// Won with enemies still alive.
const ENDED: &[Say] = &[
    Say("The bomb does the rest. Round won.", &["won", "exploded"]),
    Say("Then the bomb goes off. That's the round, from {chance} percent.", &["won", "exploded", "unlikely"]),
    Say("Nobody gets to the bomb in time. Round yours.", &["won", "exploded"]),
    Say("And the clock does the rest. Round won.", &["won", "ran_out"]),
    Say("They run out of time. Round yours.", &["won", "ran_out"]),
    Say("And the bomb goes off anyway. Cruel, that.", &["lost", "exploded"]),
    Say("Then the bomb goes off, and the round's theirs. You did your part.", &["lost", "exploded"]),
];

/// For a best round that isn't much of one. Only opinions.
const SMALL_PRAISE: &[Say] = &[
    Say("Not a highlight reel. But I'd build on it.", &[]),
    Say("Small, but tidy. I'll take it.", &[]),
    Say("I've seen worse days start better.", &[]),
    Say("Nobody claps for this. I do, quietly.", &[]),
    Say("It's not much. It's honest work.", &[]),
    Say("You won't frame it. I'd still keep it.", &[]),
    Say("Boring, useful, good. I like boring.", &[]),
    Say("That's a brick. Houses are made of those.", &[]),
];

/// The same where saving the gun was a choice.
const SAVED: &[Say] = &[Say("I'd have saved. I'd have been wrong.", &["could_save"])];

/// After a round won alone. Only opinions.
const CLUTCH_PRAISE: &[Say] = &[
    Say("My coffee went cold watching that. Worth it.", &[]),
    Say("That's the round your friends hear about. Repeatedly.", &[]),
    Say("I'd stopped breathing. I'm told that's bad.", &[]),
    Say("You make panic look like a plan.", &[]),
    Say("Calm hands. I'd bottle that and sell it.", &[]),
    Say("Somebody on your team is already taking credit for this.", &[]),
    Say("That's nerve. I can't coach nerve.", &[]),
];

/// Only opinions, for a moment with nothing wrong in it: they lived.
const SPOTLESS: &[Say] = &[
    Say("No notes. Enjoy that, it won't last.", &[]),
    Say("I tried to find something to moan about. Nothing.", &[]),
    Say("Clean. Not much left for me to do here.", &[]),
    Say("I've got nothing. Honestly, nothing. Next.", &[]),
    Say("I wrote one word in my notes. It's yes.", &[]),
    Say("If it's always like that, I'm overpaid.", &[]),
];

/// Only opinions.
const PRAISE: &[Say] = &[
    Say("I'd watch that one twice.", &[]),
    Say("If you show your friends one round, show them this one.", &[]),
    Say("More of that and I'm out of a job.", &[]),
    Say("Lovely. Moving on before you get used to it.", &[]),
    Say("That's the player I want every round.", &[]),
    Say("I may have smiled. Don't tell anyone.", &[]),
    Say("I'd have taken half of that.", &[]),
    Say("Annoyingly good. Right.", &[]),
    Say("Do that every week and I'll run out of jokes.", &[]),
    Say("That's how it looks when you trust yourself.", &[]),
    Say("I'd charge people to see that.", &[]),
    Say("Remember how that felt. Then do it again.", &[]),
    Say("Good round. I said it. It's on record.", &[]),
    Say("Print that one. Put it on the fridge.", &[]),
    Say("That's worth an early night and no more queueing. You won't listen.", &[]),
    Say("Somebody taught you well. Or nobody did. Either way.", &[]),
    Say("I've paid money to watch worse.", &[]),
    Say("That's a round with your name on it.", &[]),
    Say("Nice. I'll deny I said so.", &[]),
    Say("You can stop smiling now. No? Fair enough.", &[]),
    Say("That gets a nod. I don't nod much.", &[]),
    Say("There are worse ways to spend a minute of your life.", &[]),
    Say("I've seen people clip less.", &[]),
    Say("That's a good habit pretending to be a good day.", &[]),
    Say("You can put that one on a T-shirt.", &[]),
];

const MISTAKE_SETUP: &[Say] = &[
    Say("Now the expensive one. Round {round}, {numbers}, you're {place}.", &["expensive"]),
    Say("Now the expensive one. Round {round}, {score}.", &["expensive"]),
    Say("Right. Round {round}. {numbers}, you're {place}.", &[]),
    Say("Then there's round {round}. {score}, {numbers}.", &[]),
    Say("Then there's round {round}. You're {place}.", &[]),
    Say("Now, round {round}. You knew this was coming. {numbers}.", &[]),
    Say("Deep breath. Round {round}, {score}. {numbers}.", &[]),
    Say("Deep breath. Round {round}. You're {place}.", &[]),
    Say("Which brings me to round {round}. {numbers}, you're {place}.", &[]),
    Say("Same player, round {round}, {score}. You're {place}.", &[]),
    Say("Now, round {round}. You knew this was coming.", &[]),
    Say("Which brings me to round {round}.", &[]),
    Say("Right, the other one. Round {round}, {score}, and you're {place}.", &[]),
    Say("Now for the bill. Round {round}. {numbers}, you're {place}.", &["expensive"]),
    Say("Enough sunshine. Round {round}, {score}.", &[]),
    Say("And then, round {round}. {numbers}. Put the popcorn down.", &[]),
];

/// What makes little sense after another mistake.
const AFTER_A_GOOD_ONE: &[&str] = &["Enough sunshine. Round {round}, {score}."];

/// What they did, said over the moment before it goes wrong.
fn choice(reason: &Reason) -> &'static [Say] {
    match reason {
        Reason::SameEnemy { .. } => &[
            Say("Stop there. This enemy already took {damage} health off you. You're on {health}, and you step out to them again.", &["same_enemy", "stepped_out"]),
            Say("Look. {damage} damage from this very enemy, seconds ago. And you step out to the same one.", &["same_enemy", "stepped_out"]),
            Say("You're on {health} health because of this player. So you step out to the same player.", &["same_enemy", "stepped_out", "all_theirs"]),
            Say("Stop there. This enemy already took {damage} health off you. You're on {health}, and you go looking for them.", &["same_enemy", "went_looking"]),
        ],
        Reason::TimeWasTheirs => &[
            Say("Stop there. The bomb's down, {bomb_time} left on it. They have to come to you. You step out anyway.", &["bomb_down", "stepped_out"]),
            Say("The bomb's down. The clock is on your side. And you go looking for them.", &["bomb_down", "went_looking"]),
            Say("Pause. The bomb's planted and ticking. You can let them come. You go looking for them.", &["bomb_down", "went_looking"]),
            Say("Pause. The bomb's planted and ticking. You can let them come. You step out.", &["bomb_down", "stepped_out"]),
            Say("{clock} on the clock, no bomb down. They have to hurry. And you go looking for them.", &["no_bomb", "went_looking"]),
            Say("{clock} on the clock, no bomb down. They have to hurry. You step out first.", &["no_bomb", "stepped_out"]),
            Say("Pause. No bomb down, {clock} left. Time's on your side, and you step out.", &["no_bomb", "stepped_out"]),
        ],
        Reason::Ahead => &[
            Say("Stop there. You're ahead, {ahead}. They need something to happen. You step out and offer it.", &["stepped_out"]),
            Say("{ahead}. You're up. No hurry at all. And you step out.", &["stepped_out"]),
            Say("You're {ahead} up. I'd happily be bored here. You step out.", &["stepped_out"]),
            Say("Stop there. You're ahead, {ahead}. They need something to happen. You go looking for them.", &["went_looking"]),
            Say("{ahead}. You're up. No hurry at all. And you go looking for them.", &["went_looking"]),
            // The numbers can change while they are said.
            Say("Stop there. You've got more players than they have. No hurry at all, and you go looking for them.", &["up", "went_looking"]),
            Say("Stop there. You've got more players than they have. No hurry at all, and you step out.", &["up", "stepped_out"]),
            Say("Pause. More of you than of them. They have to take the risk here, and you take it for them.", &["up", "stepped_out"]),
        ],
        Reason::Pushing { .. } => &[
            Say("Stop there. {ahead}. They have to come to you, and you're running at them.", &["pushing", "their_move"]),
            Say("{ahead}, and you're running at them. It isn't a race.", &["pushing"]),
            Say("{ahead}. You could sit down with a coffee. You run at them instead.", &["pushing"]),
            Say("Look at your feet. {ahead}, no hurry at all, and you're running.", &["pushing"]),
            Say("Pause. More of you than of them, and you're the one in a hurry.", &["pushing", "up"]),
        ],
        Reason::Alone { .. } => &[
            Say("Stop there. Your nearest teammate is {alone_metres} away. You step out on your own.", &["stepped_out"]),
            Say("Look at the gap. {alone_metres} to your nearest teammate, and you step out.", &["stepped_out"]),
            Say("Before you step out, check who's with you. Nearest teammate: {alone_metres} away.", &["stepped_out"]),
            Say("Stop there. {alone_metres} to your nearest teammate. That's a long way to run for a trade.", &["alone"]),
            Say("Look around you. The nearest teammate is {alone_metres} away.", &["alone"]),
            // Without the number, for when it changes too soon.
            Say("Stop there. Look around you. No teammate's anywhere near.", &["nobody_near"]),
        ],
        Reason::TwoAngles { .. } => &[
            Say("Stop there. You step out, and count who has a line to you. {enemies_n} of them.", &["stepped_out", "two_angles"]),
            Say("You step out, and {enemies_n} enemies can see you at once.", &["stepped_out", "two_angles"]),
            Say("One step out, and you're in view of {enemies_n} enemies together.", &["stepped_out", "two_angles"]),
        ],
        // Never the main thing: a remark at most.
        Reason::Unused => &[],
        Reason::Low { .. } => &[
            Say("Stop there. You're on {health} health, with {mates} still alive. And you're the one stepping out.", &["low", "stepped_out"]),
            Say("{health} health. {mates} still up. I'd let somebody else go first. You step out.", &["low", "stepped_out"]),
            Say("Stop there. You're on {health} health, with {mates} still alive. And you go looking for them.", &["low", "went_looking"]),
            Say("{health} health, with {mates} still alive. That's for hiding, and you're out for a walk.", &["low", "on_the_move"]),
            Say("Look at your health. {health}. You've got {mates} for this, and you keep moving.", &["low", "on_the_move"]),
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
            Say("Look at your hands. Knife out. Very sporting.", &["knife"]),
            Say("Pause. You meet this one knife in hand.", &["knife"]),
        ],
        Reason::NoGun { .. } => &[
            Say("Stop there. You're holding a grenade, not a gun.", &["grenade_out"]),
            Say("Look at your hands. That's a grenade. It was never going to win this one.", &["grenade_out"]),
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

/// The same in fewer words, for when a teammate falls while the others are said.
fn plainly(reason: &Reason) -> &'static [Say] {
    match reason {
        Reason::Low { .. } => &[
            Say("You're on {health} health, and you step out.", &["low", "stepped_out"]),
            Say("You're on {health} health, and you go looking for them.", &["low", "went_looking"]),
            Say("You're on {health} health, and you keep moving.", &["low", "on_the_move"]),
        ],
        _ => &[],
    }
}

/// Why it matters. General advice, nothing about this match.
fn why(reason: Option<&Reason>) -> &'static [Say] {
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

/// A second thing to point at, in a few words.
fn also(reason: &Reason) -> &'static [Say] {
    match reason {
        Reason::Alone { .. } => &[
            Say("Nearest teammate: {alone_metres} away.", &[]),
            Say("And your nearest teammate is {alone_metres} off.", &[]),
            Say("And no teammate's anywhere near.", &["nobody_near"]),
        ],
        Reason::Unused => &[
            Say("With {nades} still on you.", &["unused"]),
            Say("And {nades} never got thrown.", &["unused"]),
            Say("{nades}, all unused.", &["unused"]),
        ],
        Reason::Low { .. } => &[Say("On {health} health, too.", &["low"])],
        Reason::Running { .. } => &[Say("And you fire on the run.", &["running"]), Say("Your first shot goes off while you're still running.", &["running"])],
        Reason::TwoAngles { .. } => &[Say("And {enemies_n} of them can see you.", &["two_angles"]), Say("In view of {enemies_n} enemies at once.", &["two_angles"])],
        Reason::Pushing { .. } => &[Say("And you're running at them while you're ahead, {ahead}.", &["pushing"]), Say("And you're running, with more players than they have.", &["pushing", "up"])],
        Reason::Ahead => &[Say("And you were ahead, {ahead}.", &[]), Say("While ahead, {ahead}.", &[])],
        Reason::CrosshairOff { .. } => &[Say("Your crosshair's about {degrees} degrees off, too.", &["crosshair"])],
        Reason::SameEnemy { .. } => &[Say("The same enemy who'd already hit you for {damage}.", &["same_enemy"])],
        Reason::TimeWasTheirs => &[
            Say("The bomb's down, too. They had to come to you.", &["bomb_down"]),
            Say("No bomb down, {clock} left. They had to hurry, not you.", &["no_bomb"]),
        ],
        Reason::NoGun { .. } => &[
            Say("And the knife's still out.", &["knife"]),
            Say("And you're still holding a grenade.", &["grenade_out"]),
            Say("And the bomb's still in your hands.", &["bomb_out"]),
        ],
        Reason::Blind { .. } => &[Say("And you walk on while you're blind.", &["blind"])],
    }
}

const FAIR: &[Say] = &[
    Say("This is the death I'd pick on, and I can't be too hard on you for it.", &["death"]),
    Say("I looked for something worse. I'm picking on this one, and gently.", &["death"]),
    Say("I won't call this a blunder. It's just the one that stung.", &["death"]),
];

/// There is no other round to show, and nothing sure to point at in this one.
const BLAMELESS: &[Say] = &[
    Say("I'm not here to shout about this one. It's just the one that hurt.", &["death"]),
    Say("No lecture on this one. It stung, so watch it anyway.", &["death"]),
];

/// The same with what speaks for the player.
const EXCUSED: &[Say] = &[
    Say("I'm not going to shout about this one. The bomb was ticking, somebody had to go.", &["death", "bomb_against"]),
    Say("Hard to be cross here. The bomb's down, and it isn't yours. You have to go.", &["death", "bomb_against"]),
    Say("In fairness, there's {clock} on the clock. Somebody had to go.", &["death", "hurry"]),
    Say("You're the last one left, {alone_numbers}. I'm only picking at how.", &["death", "last_alive"]),
    Say("On your own, {alone_numbers}. Most people lose this one. I'll be gentle.", &["death", "last_alive"]),
    Say("They flash you first, and I can't blame you for a white screen.", &["death", "flashed"]),
    Say("You're blind here, and it's their flash. So, gently.", &["death", "flashed"]),
];

/// Said after the death.
const TRADED: &[Say] = &[
    Say("A teammate gets them back inside {trade_time}, so it wasn't for nothing.", &[]),
    Say("Your team trades it inside {trade_time}. That softens it.", &[]),
    Say("Inside {trade_time} a teammate evens it up. Thank them.", &[]),
];

const GOT_ONE: &[Say] = &[
    Say("To be fair, you'd just taken one of them down.", &["got_one"]),
    Say("You did get one first. I haven't forgotten.", &["got_one"]),
    Say("One of theirs went just before you. Credit where it's due.", &["got_one"]),
];

const BOMB_LOST: &[Say] = &[
    Say("And the bomb drops with you.", &["bomb_lost"]),
    Say("You had the bomb, too. Now it's on the floor.", &["bomb_lost"]),
];

/// What the line about the death left out.
const KILLER: &[Say] = &[
    Say("They were {killer_place}, {killer_metres} away.", &["death"]),
];

const DEATH: &[Say] = &[
    Say("{killer_metres}, {killer_weapon}. Down you go.", &["death"]),
    Say("The {killer_weapon} gets you from {killer_metres}.", &["death"]),
    Say("One {killer_weapon} {killer_place}, and that's you done.", &["death"]),
    Say("And that's you, dead {place}.", &["death"]),
    Say("{killer_metres} away there's an {killer_weapon}, and that's that.", &["death", "an"]),
    Say("The {killer_weapon} takes you, and nobody trades it back.", &["death", "untraded"]),
    Say("You go down {place}. Nobody trades it.", &["death", "untraded"]),
    Say("Down you go.", &["death"]),
];

const COST: &[Say] = &[
    Say("Your side goes from {from_chance} percent to {to_chance}.", &["fell", "lost"]),
    Say("That's {from_chance} percent turning into {to_chance}.", &["fell", "lost"]),
    Say("{from_chance} percent before it. {to_chance} after.", &["fell", "lost"]),
    Say("The round was at {from_chance} percent. Now it's {to_chance}. And they take it.", &["fell", "lost"]),
    Say("{from_chance} percent becomes {to_chance}, and the round's theirs.", &["fell", "lost"]),
    Say("Round lost.", &["lost"]),
    Say("From {from_chance} percent to {to_chance}. Your team still won it. Buy them something.", &["fell", "won"]),
    Say("{from_chance} percent before it, {to_chance} after. And your team still won it. I'd send flowers.", &["fell", "won"]),
    Say("{from_chance} percent down to {to_chance}. Somebody else had to fix that.", &["fell", "won", "in_trouble"]),
    Say("{from_chance} percent becomes {to_chance}. Your team drags it back without you.", &["fell", "won", "in_trouble"]),
    Say("Your team still won it. I'd not make a habit of that.", &["won"]),
];

/// Instead, when they were well ahead: the chance hardly moved, and it was
/// the start of losing the round.
const THROWN: &[Say] = &[
    Say("You had {lead} than they did, and they still took the round.", &["thrown", "lost"]),
    Say("That was a round with {lead} on your side. They won it anyway.", &["thrown", "lost"]),
    Say("Doesn't sound like much, with {lead}. And they still took the round.", &["thrown", "lost"]),
    Say("{lead} than them, and it still ends up theirs. It has to start somewhere.", &["thrown", "lost"]),
];

/// After a death that was hardly avoidable. Only opinions.
const PICKY: &[Say] = &[
    Say("Picky? Yes. That's the job.", &[]),
    Say("A small thing. I collect those.", &[]),
    Say("I'd forgive it. I'd also fix it.", &[]),
    Say("Yes, I'm being fussy. You'll thank me later.", &[]),
    Say("It's a detail. Good players are made of details.", &[]),
];

/// Only opinions.
fn verdict(reason: Option<&Reason>) -> &'static [Say] {
    match reason {
        Some(Reason::SameEnemy { .. }) => &[Say("I'd have let that one go.", &[]), Say("I admire the grudge. I'd have moved.", &[])],
        Some(Reason::TimeWasTheirs) => &[Say("I'd have sat still and been rude about it.", &[]), Say("I'd have made them come and get me.", &[])],
        Some(Reason::Ahead | Reason::Pushing { .. }) => &[Say("I'd have waited.", &[]), Say("I'd have held, and let them get nervous.", &[])],
        Some(Reason::Alone { .. }) => &[
            Say("I'd have waited for company.", &[]),
            Say("Brave. I'd have taken a friend.", &[]),
            Say("I'd have let someone catch up.", &[]),
            Say("I like independence. Just not there.", &[]),
            Say("I'd have stayed near the others. It's warmer.", &[]),
        ],
        Some(Reason::TwoAngles { .. }) => &[Say("I'd have picked one of those fights, not both.", &[]), Say("I'd have taken them one at a time.", &[])],
        Some(Reason::Low { .. }) => &[Say("I'd have gone second.", &[]), Say("I'd have watched someone else's back there.", &[])],
        Some(Reason::Running { .. }) => &[
            Say("I'd have taken the half second.", &[]),
            Say("I'd have stopped first.", &[]),
            Say("I'd have been late and accurate.", &[]),
        ],
        Some(Reason::NoGun { .. }) => &[Say("I'd have had the gun up a corner earlier.", &[]), Say("I'd have switched sooner.", &[])],
        Some(Reason::Blind { .. }) => &[Say("I'd have sat that one out.", &[]), Say("I'd have backed off until I could see.", &[])],
        Some(Reason::CrosshairOff { .. }) => &[Say("I'd have aimed at the corner before I went.", &[]), Say("I'd have lined it up before I went.", &[])],
        Some(Reason::Unused) | None => &[Say("I'd probably have done the same.", &[])],
    }
}

/// The one thing to do next time. Only advice.
fn next(reason: Option<&Reason>) -> &'static [Say] {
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

const SIGN_OFF: &[Say] = &[
    Say("Go on. Queue up.", &[]),
    Say("That's it. See you after the next one.", &[]),
    Say("Do that, and I'll have to find a new complaint.", &[]),
    Say("That's all. Good game.", &[]),
    Say("One habit. I'll be watching.", &[]),
    Say("Simple. Annoying, but simple.", &[]),
    Say("Off you go. Make me proud, or at least less busy.", &[]),
    Say("Now drink some water. Then queue.", &[]),
    Say("Try it once. Then try it when it matters.", &[]),
    Say("I'll be here. I'm always here.", &[]),
    Say("Class dismissed.", &[]),
    Say("You've got this. I've got my notes.", &[]),
    Say("Until next time. Bring a good round.", &[]),
    Say("That's one thing. I had a list, I was being kind.", &[]),
    Say("Go and win something.", &[]),
    Say("Come back with a worse mistake. No, wait. A smaller one.", &[]),
    Say("Same time next match?", &[]),
    Say("Good talk. Mostly me, but good.", &[]),
    Say("Send this to a teammate. They've got habits too.", &[]),
    Say("Fix that, and we'll argue about something smaller.", &[]),
    Say("Right. Back to work, both of us.", &[]),
    Say("And smile. It's a game.", &[]),
    Say("I believe in you. It's in my contract.", &[]),
    Say("End of lecture. Go play.", &[]),
    Say("One match at a time. See you soon.", &[]),
    Say("If it works, it was my idea.", &[]),
];

/// Goodbyes that take for granted that something went wrong.
const TO_FIX: &[&str] = &[
    "Do that, and I'll have to find a new complaint.",
    "One habit. I'll be watching.",
    "That's one thing. I had a list, I was being kind.",
    "Come back with a worse mistake. No, wait. A smaller one.",
    "Send this to a teammate. They've got habits too.",
    "Fix that, and we'll argue about something smaller.",
];

/// Instead of a second round, when there is none to show. Only opinions.
const NO_SECOND: &[Say] = &[
    Say("Normally there's a second half, where I complain. Today you get one round, and an early finish.", &[]),
    Say("This is the bit where I usually pull you apart. Not today. I'll save my voice.", &[]),
];

/// After two good rounds. Only opinions.
const TWICE_GOOD: &[Say] = &[
    Say("Two rounds, no complaints. I hardly know what to do with myself.", &[]),
    Say("So that's twice. Once is luck. Twice, I start taking notes.", &[]),
    Say("Two good ones. I had a whole speech ready, and now I can't use it.", &[]),
    Say("Two for the collection. I'd still like a third.", &[]),
    Say("That's two I'd keep. Don't let it go to your head. A little is fine.", &[]),
    Say("Good twice in one match. Your secret's out.", &[]),
    Say("Two rounds worth watching. Most people would settle for one.", &[]),
    Say("I'm meant to balance praise with criticism. Today the scales are broken.", &[]),
];

/// Before the advice. Only opinions.
const SUM_UP: &[Say] = &[
    Say("So. One to keep, one to fix.", &[]),
    Say("Good round, bad round, same hands. That's the encouraging part.", &[]),
    Say("Keep the first one. Learn from the second.", &[]),
    Say("The good one's no accident. The other one's no disaster.", &[]),
];

/// After two mistakes. Only opinions.
const TWICE_BAD: &[Say] = &[
    Say("So that's two. Both fixable. I only bring up the fixable ones.", &[]),
    Say("Two to learn from. Here's the one I'd start with.", &[]),
    Say("That's two. I've seen worse. I've seen much worse.", &[]),
    Say("Two rounds, same player. The next one can look different.", &[]),
];

/// After a mistake and then a good round: back to what there is to learn. Only opinions.
const BACK_TO_IT: &[Say] = &[
    Say("One to fix, one to keep. Back to the first one.", &[]),
    Say("That's the nice part over. Now, about that first round.", &[]),
    Say("Same hands in both. That's the encouraging part. So, the first one.", &[]),
    Say("Keep the second one. Learn from the first.", &[]),
];

/// The same after a death nobody is to blame for. Only opinions.
const NOBODYS_FAULT: &[Say] = &[
    Say("One to forget, one to keep.", &[]),
    Say("One that hurt, one that didn't. Most matches are like that.", &[]),
    Say("Forget the first one. Keep the second.", &[]),
];

/// The good round after a mistake.
const BRIGHT_SETUP: &[Say] = &[
    Say("Now the one I'd keep. Round {round}, {numbers}.", &[]),
    Say("Now the one I'd keep. Round {round}, {score}, and you're {place}.", &[]),
    Say("And here's the good one. Round {round}. {numbers}, you're {place}.", &[]),
    Say("And here's the good one. Round {round}, {score}.", &[]),
    Say("Better now. Round {round}, {score}, {numbers}.", &[]),
    Say("Better now. Round {round}. You're {place}.", &[]),
    Say("As promised, something nicer. Round {round}, {numbers}.", &[]),
    Say("On to round {round}. I liked this one.", &[]),
];

/// Says nothing about the player's deaths: that none could be blamed on them is
/// more than anyone knows.
const ENCORE_SETUP: &[Say] = &[
    Say("And there's another one I'd keep. Round {round}, {numbers}.", &[]),
    Say("One more, because it's worth it. Round {round}, {numbers}.", &[]),
    Say("Next one. Round {round}, {score}, and you're {place}.", &[]),
    Say("Now, a second helping. Round {round}, {numbers}.", &[]),
    Say("Stay there. Round {round}'s worth a look too. {numbers}.", &[]),
    Say("On to round {round}. {score}, {numbers}.", &[]),
    Say("And then there's round {round}. {numbers}, you're {place}.", &[]),
    Say("That wasn't the only one. Round {round}, {score}.", &[]),
    Say("The complaining can wait. Round {round}, {score}.", &[]),
    Say("Round {round} next. I marked that one as well.", &[]),
];

/// Turns of phrase that sound like the same sentence again when a film has two of a row.
const TURNS: &[&[&str]] = &[
    &["gets one", "one with the", "headshot with the", "in a row with the"],
    &["one down"],
    &["you find one"],
    &["{gap} later"],
    &["that makes it"],
    &["inside {span}", "inside {group_span}"],
    &["{kills}"],
];

/// How many turns of phrase of `template` were heard before.
fn echoes(template: &str, said: &[&'static str]) -> usize {
    let has = |text: &str, turn: &[&str]| turn.iter().any(|t| text.to_lowercase().contains(t));
    TURNS.iter().filter(|turn| has(template, turn) && said.iter().any(|s| has(s, turn))).count()
}

/// Picks templates: which one follows from the match, none is used twice.
struct Writer {
    state: u64,
    used: HashSet<&'static str>,
    /// What the film says so far, without what is only ruled out.
    said: Vec<&'static str>,
}

impl Writer {
    /// Seeded by who it is about and when things happened.
    fn new(moments: &Moments) -> Writer {
        let ticks = moments.takes.iter().flat_map(|t| t.replay.kills.iter().map(|k| k.tick as u64));
        let state = ticks.chain([moments.hero]).fold(0xcbf2_9ce4_8422_2325u64, |hash, n| (hash ^ n).wrapping_mul(0x0100_0000_01b3));
        Writer { state, used: HashSet::new(), said: Vec::new() }
    }

    /// SplitMix64.
    fn random(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.state ^ (self.state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// One of the templates the facts allow, sooner one that says more, and
    /// one that sounds like an earlier sentence only when there is no other.
    fn say(&mut self, from: &[Say], facts: &Facts) -> Option<Draft> {
        let known = |say: &Say| slots(say.0).chain(say.1.iter().copied()).all(|f| facts.0.contains_key(f));
        // Drawn whether or not anything fits, so the rest of the film stays as it was.
        let random = self.random();
        let mut open: Vec<&Say> = from.iter().filter(|s| known(s) && !self.used.contains(s.0)).collect();
        let fewest = open.iter().map(|s| echoes(s.0, &self.said)).min()?;
        open.retain(|s| echoes(s.0, &self.said) == fewest);
        let weight = |s: &Say| (1 + slots(s.0).count() + s.1.len()).pow(2) as u64;
        let total: u64 = open.iter().map(|s| weight(s)).sum();
        let mut at = random % total.max(1);
        let chosen = open.into_iter().find(|s| {
            let here = at < weight(s);
            at = at.saturating_sub(weight(s));
            here
        })?;
        self.used.insert(chosen.0);
        self.said.push(chosen.0);
        Some(filled(chosen, facts))
    }
}

/// A sentence on its way to becoming a [`Line`].
#[derive(Debug, Clone)]
struct Draft {
    text: String,
    spoken: String,
    claims: Vec<Claim>,
    template: &'static str,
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
    Draft { text: words::sentences(&text), spoken: words::sentences(&spoken), claims, template: say.0 }
}

/// A line and how gladly it is left out when there is too much to say: 0 never.
struct Written {
    line: Line,
    spare: u8,
}

/// What the voice says in a film.
pub struct Script {
    /// In order. The edit gives them their times.
    pub lines: Vec<Line>,
    /// What is shown beside the best round, as the coach tells it.
    pub second: Second,
}

/// Writes the film's script.
///
/// `unfit` are templates that turned out untrue at the moment they are heard.
pub fn write(moments: &Moments, unfit: &HashSet<&'static str>) -> Script {
    let mut writer = Writer { used: unfit.clone(), ..Writer::new(moments) };
    let mut out = Vec::new();
    let first = moments.best.as_ref().filter(|best| best.take == 0);
    if let Some(best) = first {
        Telling { moments, take: best.take, part: Part::Best }.tell_best(&mut writer, best, &mut out);
    } else if let Some(mistake) = &moments.mistake {
        let hook = if moments.lesser.is_some() { TWICE_BAD_HOOK } else { BAD_HOOK };
        let draft = writer.say(hook, &Facts::default());
        Telling { moments, take: mistake.take, part: Part::Hook }.push(&mut out, Part::Hook, mistake.death, 0, draft);
    }
    if moments.lesser.is_some() {
        writer.used.extend(AFTER_A_GOOD_ONE);
    }
    let mut mistake = None;
    let mut second = if moments.mistake.is_some() { Second::ToFix } else { Second::Good };
    for m in moments.lesser.iter().chain(&moments.mistake) {
        let telling = Telling { moments, take: m.take, part: Part::Mistake };
        // What can't be said at the moment it is about is no lesson either.
        let m = telling.sayable(m, &writer.used);
        telling.tell_mistake(&mut writer, &m, &mut out);
        if m.lesson().is_none() {
            second = Second::Hurt;
        }
        mistake = Some(m);
    }
    if let Some(encore) = &moments.encore {
        Telling { moments, take: encore.take, part: Part::Mistake }.tell_encore(&mut writer, encore, ENCORE_SETUP, &mut out);
    }
    if let Some(best) = moments.best.as_ref().filter(|best| best.take > 0) {
        Telling { moments, take: best.take, part: Part::Best }.tell_encore(&mut writer, best, BRIGHT_SETUP, &mut out);
    }
    outro(moments, mistake.as_ref(), &mut writer, &mut out);
    Script { lines: trimmed(out), second }
}

fn trimmed(mut lines: Vec<Written>) -> Vec<Line> {
    while lines.iter().map(|l| words::count(&l.line.spoken)).sum::<usize>() > MOST_WORDS {
        let Some(i) = (0..lines.len()).filter(|&i| lines[i].spare > 0).max_by_key(|&i| lines[i].spare) else { break };
        lines.remove(i);
    }
    lines.into_iter().map(|l| Line { spare: l.spare, ..l.line }).collect()
}

/// Which line to leave out next when the words, once spoken, are too long for
/// the film: a remark first, then a detail nobody misses, then how a round
/// ended, and the advice at last. `None` when only what the story needs is left.
pub fn least_needed(lines: &[Line]) -> Option<usize> {
    let remark = |l: &Line| l.claims.is_empty();
    let spared = (0..lines.len()).filter(|&i| lines[i].spare > if remark(&lines[i]) { 0 } else { 1 });
    let detail = spared.max_by_key(|&i| (remark(&lines[i]), lines[i].spare));
    let ended = || (0..lines.len()).filter(|&i| lines[i].spare > 0).max_by_key(|&i| lines[i].spare);
    let advice = || (0..lines.len()).rfind(|&i| lines[i].part_of == Some(Part::Outro) && remark(&lines[i]));
    detail.or_else(ended).or_else(advice)
}

fn outro(moments: &Moments, mistake: Option<&Mistake>, writer: &mut Writer, out: &mut Vec<Written>) {
    let nothing = Facts::default();
    let reason = mistake.and_then(Mistake::lesson);
    let take = moments.takes.len() - 1;
    let about = out.iter().rev().find_map(|w| w.line.about);
    let (sum_up, spared) = match (&moments.mistake, &moments.encore) {
        (Some(_), _) if moments.lesser.is_some() => (TWICE_BAD, 4),
        // Or the advice would seem to be about the good round.
        (Some(_), _) if moments.best.as_ref().is_some_and(|best| best.take > 0) => if reason.is_some() { (BACK_TO_IT, 0) } else { (NOBODYS_FAULT, 4) },
        (Some(_), _) => (SUM_UP, 6),
        (None, Some(_)) => (TWICE_GOOD, 4),
        (None, None) => (NO_SECOND, 0),
    };
    // Without something to work on, nobody is told to fix it.
    let sign_off: Vec<Say> = SIGN_OFF.iter().filter(|s| reason.is_some() || !TO_FIX.contains(&s.0)).copied().collect();
    for (says, spare) in [(sum_up, spared), (next(reason), 0), (&sign_off, 1)] {
        if let Some(draft) = writer.say(says, &nothing) {
            out.push(Written { line: line(Part::Outro, take, about, draft), spare });
        }
    }
}

fn line(part: Part, take: usize, about: Option<i32>, draft: Draft) -> Line {
    Line { part_of: Some(part), take, text: draft.text, spoken: draft.spoken, about, claims: draft.claims, template: draft.template, ..Default::default() }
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
        // Everyone still alive on both sides goes without saying, and nobody counts against zero.
        if !matches!(alive, Claim::Alive { own: 5, enemies: 5, .. } | Claim::Alive { enemies: 0, .. }) {
            facts.add("numbers", numbers, vec![alive]);
        }
        if let Some((place, at)) = self.place(self.me(), tick) {
            facts.add("place", place, vec![at]);
        }
        if let Some(m) = self.moments.mistake.as_ref().filter(|_| self.take == 0 && self.part != Part::Mistake) {
            facts.add("bad_part", "", vec![Telling { take: m.take, ..*self }.killed(m.kill)]);
        }
        if let Some(second) = &self.moments.encore {
            facts.add("good_too", "", vec![Telling { take: second.take, ..*self }.numbers(second.beats[0].tick).1]);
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
        if chance < 0.275 {
            facts.add("unlikely", "", vec![claim]);
        }
    }

    /// What happened between the hero's last beat and the end of the round.
    fn add_rest(&self, best: &Best, facts: &mut Facts) {
        let replay = &self.take().replay;
        let (last, end) = (best.beats.last().map_or(best.to, |b| b.tick), replay.end_tick);
        // Told after their death, if that is shown.
        let from = best.fell.map_or(last, |fell| replay.kills[fell].tick);
        let seconds = (end - from) as f32 / replay.tickrate;
        let took = Claim::Seconds { from, to: end, seconds };
        if let Some(won) = facts.0.get("won").cloned().filter(|_| seconds <= DECIDED_SECONDS) {
            facts.add("decided", "", [won.claims, vec![took.clone()]].concat());
        } else if (2.0..=60.0).contains(&seconds) {
            if seconds >= LONG_REST_SECONDS {
                facts.add("long_rest", "", vec![took.clone()]);
            }
            facts.add("later", words::counted(seconds.round() as usize, "second"), vec![took]);
        }
        let more = pick::kills_between(replay, self.me(), last + 1, end);
        if more > 0 {
            facts.add("more", words::number(more), vec![Claim::KillsBetween { player: self.moments.hero, from: last + 1, to: end, count: more }]);
        }
        if let Some(fell) = best.fell.filter(|&fell| pick::after_it_all(replay, self.me(), fell)) {
            facts.add("after_all", "", vec![self.killed(fell)]);
        } else if let Some(fell) = best.fell {
            facts.add("fell_after", "", vec![self.killed(fell)]);
            let theirs = replay.kills[fell].killer.is_some_and(|k| pick::side_of(replay, k) != self.side());
            if theirs {
                facts.add("got_back", "", vec![self.killed(fell)]);
                // "Straight after" and "that trade" are about a kill just before, not about a plant.
                let just_before = |k: &usize| (replay.kills[fell].tick - replay.kills[*k].tick) as f32 <= pick::FELL_SECONDS * replay.tickrate;
                let kill = best.beats.iter().rev().find_map(|b| if let Act::Kill(kill) = b.act { Some(kill) } else { None });
                if let Some(kill) = kill.filter(just_before) {
                    facts.add("kill", "", vec![self.killed(kill)]);
                }
                // Nobody calls it a good trade that lost the round.
                if best.won {
                    facts.add("paid_off", "", vec![self.numbers(replay.kills[fell].tick).1]);
                }
            }
        } else if let Some(fell) = self.falls_later(best) {
            facts.add("fell_later", "", vec![self.killed(fell)]);
        }
    }

    /// The enemy's kill of the hero after what is shown, in the same round.
    fn falls_later(&self, best: &Best) -> Option<usize> {
        let replay = &self.take().replay;
        let last = best.beats.last().map_or(best.to, |b| b.tick);
        let theirs = |by: Option<u8>| by.is_some_and(|by| pick::side_of(replay, by) != self.side());
        replay.kills.iter().position(|k| k.victim == self.me() && (last..replay.end_tick).contains(&k.tick) && theirs(k.killer))
    }

    /// Everything the hero did in the stretch, for the hook and the end.
    fn sum(&self, best: &Best, facts: &mut Facts) {
        let replay = &self.take().replay;
        let kills: Vec<i32> = best.beats.iter().filter(|b| matches!(b.act, Act::Kill(_))).map(|b| b.tick).collect();
        let [first, .., last] = kills[..] else { return };
        let count = kills.len();
        // "Three kills" of a round with four would sell them short.
        if count != pick::kills_between(replay, self.me(), replay.live_tick, replay.end_tick) {
            return;
        }
        let claim = Claim::KillsBetween { player: self.moments.hero, from: first, to: last, count };
        facts.add("kills", words::counted(count, "kill"), vec![claim]);
        let (whole, seconds) = whole_seconds(first, last, replay.tickrate);
        if whole <= 5 * count {
            facts.add("span", words::counted(whole, "second"), vec![Claim::Seconds { from: first, to: last, seconds }]);
        }
    }

    /// The numbers of a clutch as they stand at `tick`.
    fn add_clutch(&self, best: &Best, tick: i32, facts: &mut Facts) {
        if best.clutch.is_none() {
            return;
        }
        let (numbers, claim) = self.numbers(tick);
        let against = claim_enemies(&claim);
        facts.add("versus", numbers, vec![claim.clone()]);
        facts.add("against", words::number(against), vec![claim.clone()]);
        if against >= 3 {
            facts.add("many", "", vec![claim.clone()]);
        }
        if let Some(won) = facts.0.get("won").cloned() {
            facts.add("clutch_won", "", [vec![claim.clone()], won.claims].concat());
            // The bomb can win it for someone already dead.
            let replay = &self.take().replay;
            if let Some(pose) = self.pose(self.me(), replay.end_tick) {
                facts.add("lived", "", vec![Claim::Health { tick: replay.end_tick, player: self.moments.hero, health: pose.health }]);
            }
        }
        // Nobody on the side of a ticking bomb thinks of saving.
        let planted = self.take().replay.bomb.iter().find(|b| b.action == BombAction::Planted && b.tick <= tick).map(|b| b.tick);
        if self.side() == Side::Ct || planted.is_none() {
            facts.add("could_save", "", vec![claim, Claim::BombDown { tick, planted_at: planted }]);
        }
    }

    fn push(&self, out: &mut Vec<Written>, part: Part, about: i32, spare: u8, draft: Option<Draft>) {
        out.extend(draft.map(|draft| Written { line: line(part, self.take, Some(about), draft), spare }));
    }

    fn tell_best(&self, writer: &mut Writer, best: &Best, out: &mut Vec<Written>) {
        let first = best.beats[0].tick;
        // At a clutch, the chance they were left with; else where the round was worst before one of the beats.
        let replay = &self.take().replay;
        let worst = best.beats.iter().min_by(|a, b| a.before.total_cmp(&b.before)).map_or(first, |b| b.since);
        let before = best.clutch.map_or_else(|| worst, |c| pick::around(replay, c.tick).1);
        let mut hook = self.round_facts(best.from);
        self.sum(best, &mut hook);
        if let Some(clutch) = best.clutch {
            // What the film shows: they may have been alone long before.
            self.add_clutch(best, clutch.tick.max(best.from), &mut hook);
        }
        self.add_chance(&mut hook, before);
        let alone = |b: &&Beat| best.clutch.is_none_or(|c| b.tick >= c.tick);
        let loudest = best.beats.iter().filter(alone).max_by(|a, b| (a.after - a.before).total_cmp(&(b.after - b.before))).map_or(first, |b| b.tick);
        let small = !best.won && best.beats.len() < 2;
        self.push(out, Part::Hook, loudest, 0, writer.say(CLUTCH_HOOK, &hook).or_else(|| writer.say(if small { SMALL_HOOK } else { HOOK }, &hook)));

        let mut setup = self.round_facts(best.from);
        // One number for the chance is enough before the end comes back to it.
        if !gives_chance(out) {
            self.add_chance(&mut setup, best.from);
        }
        self.push(out, self.part, best.from, 0, writer.say(BEST_SETUP, &setup));
        if let Some(pose) = self.pose(self.me(), best.from).filter(|p| p.health <= 50 && pick::alive(replay, self.me(), best.from).1 > 0) {
            let claim = Claim::Health { tick: best.from, player: self.moments.hero, health: pose.health };
            setup.add("own_health", words::number(pose.health as usize), vec![claim]);
            self.push(out, self.part, best.from, 3, writer.say(ALSO_SETUP, &setup));
        }
        if out.len() > 1 && gives_chance(&out[1..]) {
            hook.0.remove("chance");
        }
        self.tell_beats(writer, best, out);
        // From one number to another is enough of them.
        if out.iter().any(|w| w.line.claims.iter().filter(|c| matches!(c, Claim::WinChance { .. })).count() > 1) {
            hook.0.remove("chance");
        }
        self.end_best(writer, best, hook, out);
        self.praise(writer, best, out);
    }

    /// Only opinions, in proportion to what they are about.
    fn praise(&self, writer: &mut Writer, best: &Best, out: &mut Vec<Written>) {
        let mut facts = Facts::default();
        if let Some(clutch) = best.clutch {
            self.add_clutch(best, clutch.tick, &mut facts);
        }
        // Even once the round is over: nobody calls it spotless then.
        let last = best.beats.last().map_or(best.to, |b| b.tick);
        let died = self.take().replay.kills.iter().any(|k| k.victim == self.me() && k.tick >= last);
        let clutch = best.clutch.and_then(|_| writer.say(&[CLUTCH_PRAISE, SAVED].concat(), &facts));
        let praise = if died { PRAISE.to_vec() } else { [PRAISE, SPOTLESS].concat() };
        let plain = || writer.say(if best.beats.len() < 2 { SMALL_PRAISE } else { &praise }, &facts);
        let about = best.fell.map_or(best.to, |fell| self.take().replay.kills[fell].tick);
        self.push(out, self.part, about, 2, clutch.or_else(plain));
    }

    /// A good round that isn't the first one shown.
    fn tell_encore(&self, writer: &mut Writer, best: &Best, setup: &[Say], out: &mut Vec<Written>) {
        self.push(out, self.part, best.from, 0, writer.say(setup, &self.round_facts(best.from)));
        self.tell_beats(writer, best, out);
        let mut facts = self.round_facts(best.from);
        self.sum(best, &mut facts);
        self.end_best(writer, best, facts, out);
        self.praise(writer, best, out);
    }

    /// How the round ended, after what the player did.
    fn end_best(&self, writer: &mut Writer, best: &Best, mut facts: Facts, out: &mut Vec<Written>) {
        let replay = &self.take().replay;
        let end = replay.end_tick;
        self.add_rest(best, &mut facts);
        let last = best.beats.last().map_or(best.to, |b| b.tick);
        // Their own death is on screen: it can't go without a word.
        let about = best.fell.map_or(last, |fell| replay.kills[fell].tick);
        let told = best.fell.is_some_and(|fell| out.iter().any(|w| w.line.claims.contains(&self.killed(fell))));
        if !told {
            self.push(out, self.part, about, 0, writer.say(FELL_AFTER_ALL, &facts).or_else(|| writer.say(FELL, &facts)));
        }
        // Decided when the time was up: the bomb or the clock did it.
        let (_, left) = pick::alive(replay, self.me(), end);
        let clock = replay.clock_at(end.into());
        let (Clock::Bomb(seconds) | Clock::Round(seconds)) = clock;
        // The clock knows nothing of a defuse in the last moment.
        let defused = replay.bomb.iter().any(|b| b.action == BombAction::Defused && b.tick <= end);
        if seconds < 0.5 && !defused && (left > 0 || !best.won) {
            let planted = replay.bomb.iter().find(|b| b.action == BombAction::Planted && b.tick < end).map(|b| b.tick);
            let on_bomb = matches!(clock, Clock::Bomb(_));
            let claims = vec![
                Claim::BombDown { tick: end - 1, planted_at: planted },
                self.numbers(end).1,
                Claim::TimeLeft { tick: end, on_bomb, seconds },
            ];
            facts.add(if on_bomb { "exploded" } else { "ran_out" }, "", claims);
        }
        if let Some(pose) = self.pose(self.me(), end).filter(|p| p.health <= 40 && best.fell.is_none()) {
            let claim = Claim::Health { tick: end, player: self.moments.hero, health: pose.health };
            facts.add("health_left", words::number(pose.health as usize), vec![claim]);
        }
        // What else they did comes before how long it took.
        let counted: Vec<Say> = WON_LATER.iter().filter(|s| s.0.contains("{more}")).copied().collect();
        let later = if facts.0.contains_key("decided") { &[][..] } else { WON_LATER };
        let end = writer.say(ENDED, &facts).or_else(|| writer.say(&counted, &facts)).or_else(|| writer.say(later, &facts)).or_else(|| writer.say(BEST_END, &facts));
        self.push(out, self.part, about, 1, end);
        self.push(out, self.part, about, 1, self.total(best, out).and_then(|facts| writer.say(TOTAL, &facts)));
    }

    /// The hero's kills in the round, if it takes a sentence of its own to know.
    fn total(&self, best: &Best, out: &[Written]) -> Option<Facts> {
        let replay = &self.take().replay;
        let count = pick::kills_between(replay, self.me(), replay.live_tick, replay.end_tick);
        let told = |c: &Claim| matches!(c, Claim::KillsBetween { count: n, .. } if *n == count);
        let here = || out.iter().filter(|w| w.line.take == self.take).flat_map(|w| &w.line.claims);
        let added = here().any(|c| matches!(c, Claim::KillsBetween { from, .. } if best.beats.last().is_some_and(|b| *from == b.tick + 1)));
        let shown = best.beats.iter().filter(|b| matches!(b.act, Act::Kill(_))).count();
        if here().any(told) || count < 2 || added || (count < 4 && shown == count) {
            return None;
        }
        let mut facts = Facts::default();
        facts.add("total", words::counted(count, "kill"), vec![Claim::KillsInRound { round: replay.round, player: self.moments.hero, count }]);
        Some(facts)
    }

    /// The beats, told in groups, and the moment they were left alone.
    fn tell_beats(&self, writer: &mut Writer, best: &Best, out: &mut Vec<Written>) {
        let breath = (ONE_BREATH_SECONDS * self.take().replay.tickrate) as i32;
        let mut groups: Vec<&[Beat]> = best.beats.chunk_by(|a, b| {
            let alone_between = best.clutch.is_some_and(|c| a.tick < c.tick && c.tick <= b.tick);
            let kills = matches!((&a.act, &b.act), (Act::Kill(_), Act::Kill(_)));
            kills && !alone_between && b.tick - a.tick <= breath
        }).collect();
        let moved = |g: &&[Beat]| rise(g);
        let last = best.beats.last().map(|b| b.tick);
        while groups.len() > MOST_GROUPS {
            // The last is how it ends: it stays.
            let least = groups.iter().enumerate().filter(|(_, g)| g.last().map(|b| b.tick) != last).min_by(|a, b| moved(a.1).total_cmp(&moved(b.1)));
            let Some((least, _)) = least else { break };
            groups.remove(least);
        }
        let mut clutch = best.clutch;
        // The start of the round may have been told with these numbers already.
        if clutch.is_some_and(|c| c.tick <= best.from) && out.last().is_some_and(|w| says_alone(&w.line.claims)) {
            clutch = None;
        }
        // Alone for less than a breath: the next kill tells how it stands.
        let blink = (1.2 * self.take().replay.tickrate) as i32;
        if clutch.is_some_and(|c| best.beats.iter().any(|b| (c.tick..c.tick + blink).contains(&b.tick))) {
            clutch = None;
        }
        let soon = (SAID_IN_SECONDS * self.take().replay.tickrate) as i32;
        let biggest = groups.iter().map(|g| rise(g)).max_by(f64::total_cmp).unwrap_or_default();
        let mut told: Option<i32> = None;
        for group in groups {
            if let Some(alone) = clutch.take_if(|c| c.tick <= group[0].tick) {
                self.tell_clutch(writer, best, alone.tick.max(best.from), out);
                told = None;
            }
            let (says, facts) = self.group(group, told);
            told = group.last().filter(|b| matches!(b.act, Act::Kill(_))).map(|b| b.tick);
            // Without the special case, the plain one.
            let mut facts = facts;
            let down = best.fell.filter(|&fell| !pick::after_it_all(&self.take().replay, self.me(), fell) && (0..=soon).contains(&(self.take().replay.kills[fell].tick - group[group.len() - 1].tick)));
            if let Some(fell) = down {
                facts.add("fell_soon", "", vec![self.killed(fell)]);
            }
            let draft = writer.say(GOING_DOWN, &facts).or_else(|| writer.say(says, &facts)).or_else(|| writer.say(KILL, &facts));
            self.push(out, self.part, group[0].tick, 0, draft);
            if rise(group) >= biggest {
                self.push(out, self.part, group[group.len() - 1].tick, 3, writer.say(RISE, &self.rise_facts(group)));
            }
        }
    }

    /// How far a few beats moved the chance, when that is worth a sentence.
    fn rise_facts(&self, group: &[Beat]) -> Facts {
        let mut facts = Facts::default();
        let replay = &self.take().replay;
        let after = pick::around(replay, group[group.len() - 1].tick).1;
        // A kill counts from the first bullet on.
        let since = match group[0].act {
            Act::Kill(i) => pick::fight_began(self.take(), self.me(), replay.kills[i].victim, group[0].tick),
            _ => group[0].since,
        };
        let ((from, from_claim), (to, to_claim)) = (self.chance(since), self.chance(after));
        // What followed from a few hits is anyone's guess.
        let theirs = !matches!(group[0].act, Act::Hurt { .. });
        if theirs && to - from >= WORTH_SAYING && after < replay.end_tick {
            facts.add("rise_from", words::percent(from), vec![from_claim]);
            facts.add("rise_to", words::percent(to), vec![to_claim]);
        }
        facts
    }

    fn tell_clutch(&self, writer: &mut Writer, best: &Best, tick: i32, out: &mut Vec<Written>) {
        let mut facts = self.round_facts(tick);
        self.add_clutch(best, tick, &mut facts);
        self.add_chance(&mut facts, pick::around(&self.take().replay, tick).1);
        self.push(out, self.part, tick, 0, writer.say(CLUTCH, &facts));
    }

    /// What there is to say about a few beats in one breath, and where from.
    /// `told` is the hero's kill the sentence before was about.
    fn group(&self, group: &[Beat], told: Option<i32>) -> (&'static [Say], Facts) {
        let replay = &self.take().replay;
        let (first, last) = (&group[0], &group[group.len() - 1]);
        let mut facts = Facts::default();
        let (after, claim) = self.numbers(last.tick);
        if claim_enemies(&claim) > 0 {
            facts.add("after", after, vec![claim]);
        }
        // Not "seven seconds later" past a kill that isn't told.
        let untold = |from: i32| pick::kills_between(replay, self.me(), from + 1, first.tick - 1) > 0;
        if let Some(earlier) = told.filter(|&t| !untold(t)) {
            let seconds = (first.tick - earlier) as f32 / replay.tickrate;
            let whole = seconds.round() as usize;
            if (2..=20).contains(&whole) {
                facts.add("gap", words::counted(whole, "second"), vec![Claim::Seconds { from: earlier, to: first.tick, seconds }]);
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
        facts.add("kill", "", vec![killed.clone()]);
        if let Some(gap) = facts.0.get_mut("gap") {
            gap.claims.push(killed.clone());
        }
        Telling::add_weapon(facts, "weapon", &kill.weapon, killed.clone());
        if kill.headshot {
            facts.add("headshot", "", vec![killed.clone()]);
        }
        if let Some(blind) = self.still_blind(kill.tick) {
            facts.add("blind_kill", "", vec![killed.clone(), blind]);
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
        let (_, earlier) = self.numbers(kill.tick - 1);
        if claim_enemies(&claim) == 0 && claim_enemies(&earlier) == 1 {
            facts.add("last_kill", "", vec![killed.clone(), claim, earlier]);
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
    }

    /// The flash the hero can't see through at `tick`.
    fn still_blind(&self, tick: i32) -> Option<Claim> {
        let take = self.take();
        let left = |b: &crate::take::Blinded| b.seconds - (tick - b.tick) as f32 / take.replay.tickrate;
        let mine = |b: &&crate::take::Blinded| b.who == self.me() && b.tick < tick && left(b) >= pick::STILL_BLIND_SECONDS;
        let b = take.blinded.iter().rfind(mine)?;
        Some(Claim::Blind { tick, from: b.tick, player: self.moments.hero, by: b.by.map(|by| self.id(by)), seconds: b.seconds })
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
        let (_, left) = self.numbers(to);
        let (_, earlier) = self.numbers(from - 1);
        if claim_enemies(&left) == 0 && claim_enemies(&earlier) == kills.len() {
            facts.add("group_last", "", vec![left, earlier]);
            if kills.len() == 2 {
                facts.add("group_two", "", claims.clone());
            }
        }
        if same && let Some((text, spoken)) = words::weapon(weapon) {
            facts.add_spoken("weapon", text.into(), spoken.into(), claims);
        }
    }

    /// The mistake without the reasons there are no fitting words for. With none
    /// left there is nothing to blame anyone for.
    fn sayable(&self, m: &Mistake, unfit: &HashSet<&'static str>) -> Mistake {
        let facts = self.mistake_facts(m);
        let fits = |say: &Say| !unfit.contains(say.0) && slots(say.0).chain(say.1.iter().copied()).all(|f| facts.0.contains_key(f));
        let gently = m.avoidable < CLEARLY_AVOIDABLE;
        let told = |r: &Reason| if gently { also(r) } else { choice(r) }.iter().any(fits);
        let mut reasons: Vec<Reason> = m.reasons.iter().filter(|r| told(r)).cloned().collect();
        if reasons.is_empty() && !gently {
            reasons.extend(m.reasons.iter().filter(|r| plainly(r).iter().any(fits)).cloned());
        }
        let avoidable = if reasons.is_empty() { 0.0 } else { m.avoidable };
        Mistake { reasons, avoidable, ..m.clone() }
    }

    fn tell_mistake(&self, writer: &mut Writer, m: &Mistake, out: &mut Vec<Written>) {
        let facts = self.mistake_facts(m);
        let mut setup = self.round_facts(m.from);
        let fair = m.avoidable < CLEARLY_AVOIDABLE;
        // What is called small later isn't called expensive now.
        setup.0.extend(facts.0.get("expensive").filter(|_| !fair).map(|f| ("expensive", f.clone())));
        // The first thing pointed at says how many there are of each.
        if !fair && matches!(m.reasons.first(), Some(Reason::Ahead | Reason::Pushing { .. })) {
            setup.0.remove("numbers");
        }
        // The first round of a film starts like any other, the next one goes on from it.
        self.push(out, self.part, m.from, 0, writer.say(if self.take == 0 { BEST_SETUP } else { MISTAKE_SETUP }, &setup));
        let mut said = 0;
        if fair && m.lesson().is_none() {
            self.push(out, self.part, m.choice, 0, writer.say(BLAMELESS, &facts));
        } else if fair {
            let draft = writer.say(EXCUSED, &facts).or_else(|| writer.say(FAIR, &facts));
            // Blind is something they are only by the end.
            let blind = draft.as_ref().is_some_and(|d| d.claims.iter().any(|c| matches!(c, Claim::Blind { .. })));
            self.push(out, self.part, if blind { m.death - 1 } else { m.choice }, 0, draft);
        } else if let Some(reason) = m.reasons.first() {
            self.push(out, self.part, self.about(m, reason), 0, writer.say(choice(reason), &facts).or_else(|| writer.say(plainly(reason), &facts)));
            said = 1;
        }
        let first = m.lesson();
        // Not the health twice, and nobody aims a knife.
        let covered = |r: &Reason| match r {
            Reason::Low { .. } => matches!(first, Some(Reason::SameEnemy { .. })),
            Reason::CrosshairOff { .. } => m.reasons.iter().any(|r| matches!(r, Reason::NoGun { .. })),
            _ => m.beside_the_point(r),
        };
        // The picture doesn't go back: what can be seen first is said first.
        // The one the advice is about stays. More than one more would leave the
        // picture standing still for the length of it.
        let mut more: Vec<(u8, &Reason)> = (if fair { 0 } else { 2 }..).step_by(if fair { 3 } else { 1 }).zip(m.reasons.iter().skip(said).filter(|r| !covered(r)).take(if fair { 2 } else { 1 })).collect();
        more.sort_by_key(|(_, r)| self.about(m, r));
        for (spare, reason) in more {
            let earliest = out.last().and_then(|w| w.line.about).unwrap_or(m.choice);
            self.push(out, self.part, self.about(m, reason).max(earliest), spare, writer.say(also(reason), &facts));
        }
        let death = writer.say(DEATH, &facts);
        let killer_told = death.as_ref().is_some_and(|d| d.claims.iter().any(|c| matches!(c, Claim::At { .. } | Claim::Distance { .. })));
        self.push(out, self.part, m.death, 0, death);
        if !killer_told {
            self.push(out, self.part, m.death, 5, writer.say(KILLER, &facts));
        }
        self.push(out, self.part, m.death, 0, writer.say(GOT_ONE, &facts));
        self.push(out, self.part, m.death, 4, writer.say(BOMB_LOST, &facts));
        self.push(out, self.part, m.death, 0, writer.say(THROWN, &facts).or_else(|| writer.say(COST, &facts)));
        self.push(out, self.part, m.death, 0, writer.say(TRADED, &facts));
        let nothing = Facts::default();
        let judged = if fair && first.is_some() { PICKY } else { verdict(first) };
        self.push(out, self.part, m.death, 2, writer.say(judged, &nothing));
        self.push(out, self.part, m.death, 3, writer.say(why(first), &nothing));
    }

    /// The tick at which a reason can be seen.
    fn about(&self, m: &Mistake, reason: &Reason) -> i32 {
        match reason {
            Reason::Running { shot, .. } => *shot,
            Reason::Pushing { tick, .. } => *tick,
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
        let (before, after) = (pick::fight_began(self.take(), killer, me, m.death), pick::around(replay, m.death).1);
        let ((from, from_claim), (to, to_claim)) = (self.chance(before), self.chance(after));
        // "From five percent to under five" says nothing.
        if words::percent(from) != words::percent(to) && from - to >= 0.05 {
            facts.add("from_chance", words::percent(from), vec![from_claim.clone()]);
            facts.add("to_chance", words::percent(to), vec![to_claim.clone()]);
            // With nobody left there is no one else who could put it right.
            let (own, enemies) = pick::alive(replay, me, m.death);
            if to < 0.5 && own > 0 {
                let left = Claim::Alive { tick: m.death, player: hero, own, enemies };
                facts.add("in_trouble", "", vec![to_claim.clone(), left]);
            }
            let fell = vec![from_claim, to_claim];
            if let Some(lost) = facts.0.get("lost").cloned().filter(|_| from - to >= EXPENSIVE) {
                facts.add("expensive", "", [fell.clone(), lost.claims].concat());
            }
            facts.add("fell", "", fell);
        }
        if matches!(cs2_analysis::weapons::short_name(&kill.weapon), "ak47" | "awp" | "aug" | "mp9" | "mp7" | "mp5sd" | "m4a1" | "m4a1_silencer" | "xm1014" | "g3sg1" | "scar20") {
            facts.add("an", "", vec![killed.clone()]);
        }
        let others = pick::alive(replay, me, m.death).0 > 0;
        if others && !pick::traded_within(replay, killer, self.side(), m.death, pick::NEVER_TRADED_SECONDS) {
            let claim = Claim::NotTraded { tick: m.death, victim: hero, killer: self.id(killer), seconds: pick::NEVER_TRADED_SECONDS };
            facts.add("untraded", "", vec![claim]);
        }
        if let Some(contact) = m.contact {
            let claim = Claim::LineOpened { tick: contact, player: hero, enemy: self.id(killer), stepped_out: m.stepped_out };
            if pick::went_looking(self.take(), me, killer, contact) {
                facts.add("went_looking", "", vec![claim.clone()]);
            }
            if m.stepped_out {
                facts.add("stepped_out", "", vec![claim]);
            }
        }
        self.add_excuses(&mut facts, m);
        let (own, enemies) = pick::alive(replay, me, m.death - 1);
        if let Some(lost) = facts.0.get("lost").cloned().filter(|_| m.thrown > 0.0 && from - to < EXPENSIVE && own >= enemies + 2) {
            let claim = Claim::Alive { tick: m.death - 1, player: hero, own, enemies };
            facts.add("lead", format!("{} more", words::counted(own - enemies, "player")), vec![claim]);
            facts.add("thrown", "", lost.claims);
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

    fn add_excuses(&self, facts: &mut Facts, m: &Mistake) {
        let replay = &self.take().replay;
        let (me, hero, excuses) = (self.me(), self.moments.hero, &m.excuses);
        if let Some(trade) = excuses.trade {
            let (whole, seconds) = whole_seconds(m.death, replay.kills[trade].tick, replay.tickrate);
            // At the same moment there is nothing to wait for.
            if seconds > 0.0 {
                let took = Claim::Seconds { from: m.death, to: replay.kills[trade].tick, seconds };
                facts.add("trade_time", words::counted(whole, "second"), vec![self.killed(m.kill), self.killed(trade), took]);
            }
        }
        if let Some(got) = excuses.got_one {
            let from = replay.kills[got].tick;
            let ago = Claim::Seconds { from, to: m.death, seconds: (m.death - from) as f32 / replay.tickrate };
            facts.add("got_one", "", vec![self.killed(got), ago]);
        }
        let (numbers, claim) = self.numbers(m.choice);
        if excuses.last_alive {
            facts.add("last_alive", "", vec![claim.clone()]);
            facts.add("alone_numbers", numbers, vec![claim]);
        }
        if excuses.pressed && self.side() == Side::Ct {
            let planted = replay.bomb.iter().find(|b| b.action == BombAction::Planted && b.tick <= m.choice).map(|b| b.tick);
            facts.add("bomb_against", "", vec![Claim::BombDown { tick: m.choice, planted_at: planted }]);
        }
        if excuses.pressed && let Clock::Round(seconds) = replay.clock_at(m.choice.into()) {
            let claims = vec![Claim::BombDown { tick: m.choice, planted_at: None }, Claim::TimeLeft { tick: m.choice, on_bomb: false, seconds }];
            facts.add("clock", words::counted(seconds as usize, "second"), claims.clone());
            facts.add("hurry", "", claims);
        }
        if let Some(blind) = excuses.flashed {
            let b = &self.take().blinded[blind];
            let by = b.by.map(|by| self.id(by));
            facts.add("flashed", "", vec![Claim::Blind { tick: m.death - 1, from: b.tick, player: hero, by, seconds: b.seconds }]);
        }
        let carried = replay.states_at(f64::from(m.death - 1)).into_iter().any(|s| s.player == me && s.gear.bomb);
        if carried && !replay.bomb.iter().any(|b| b.tick <= m.death) {
            facts.add("bomb_lost", "", vec![Claim::HasBomb { tick: m.death - 1, player: hero }, self.killed(m.kill)]);
        }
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
                facts.add("damage", words::number(*damage as usize), vec![claim.clone()]);
                self.add_health(facts, m.choice);
                if self.pose(me, m.choice).is_some_and(|p| p.health + damage == 100) {
                    facts.add("all_theirs", "", vec![claim]);
                }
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
            Reason::Ahead | Reason::Pushing { .. } => {
                let tick = if let Reason::Pushing { tick, .. } = reason { *tick } else { m.choice };
                if let Reason::Pushing { speed, .. } = reason {
                    facts.add("pushing", "", vec![Claim::Speed { tick, player: hero, speed: *speed }]);
                    let planted = replay.bomb.iter().find(|b| b.action == BombAction::Planted && b.tick <= tick).map(|b| b.tick);
                    if planted.is_some() == (self.side() == Side::T) {
                        facts.add("their_move", "", vec![Claim::BombDown { tick, planted_at: planted }]);
                    }
                }
                let (numbers, claim) = self.numbers(tick);
                facts.add("ahead", numbers, vec![claim.clone()]);
                facts.add("up", "", vec![claim]);
            }
            Reason::Alone { teammate, units } => {
                let claim = Claim::NearestTeammate { tick: m.choice, player: hero, teammate: self.id(*teammate), units: *units };
                facts.add("alone", "", vec![claim.clone()]);
                if *units >= 17.0 * UNITS_PER_METRE {
                    facts.add("nobody_near", "", vec![claim.clone()]);
                }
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
                    if let Some(pose) = self.pose(me, m.choice).filter(|p| pick::speed(p) >= pick::ON_THE_MOVE) {
                        facts.add("on_the_move", "", vec![Claim::Speed { tick: m.choice, player: hero, speed: pick::speed(&pose) }]);
                    }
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
                facts.add(name, "", vec![Claim::Holding { tick: pick::hands_tick(replay, m.death), player: hero, weapon: as_recorded(weapon).to_string() }]);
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
                let opened = Claim::LineOpened { tick, player: hero, enemy: self.id(enemy), stepped_out: m.stepped_out };
                facts.add("crosshair", "", vec![claim.clone(), opened]);
                facts.add("degrees", words::number(degrees.round() as usize), vec![claim]);
            }
        }
    }
}

/// The recording calls a CT's fire grenade this.
fn as_recorded(weapon: &str) -> &str {
    if weapon == "incendiary" { "incgrenade" } else { weapon }
}

/// How far a few beats moved their side's chance up.
fn rise(group: &[Beat]) -> f64 {
    group.iter().map(|b| (b.after - b.before).max(0.0)).sum()
}

fn says_alone(claims: &[Claim]) -> bool {
    claims.iter().any(|c| matches!(c, Claim::Alive { own: 1, .. }))
}

fn gives_chance(lines: &[Written]) -> bool {
    lines.iter().any(|w| w.line.claims.iter().any(|c| matches!(c, Claim::WinChance { .. })))
}

fn claim_enemies(claim: &Claim) -> usize {
    if let Claim::Alive { enemies, .. } = claim { *enemies } else { 0 }
}

#[cfg(test)]
mod tests {
    use cs2_analysis::replay::{Bomb, Frame, Player, State};

    use super::*;

    /// Every template there is, and whether it may only give an opinion.
    fn templates() -> Vec<(Say, bool)> {
        let reasons = [
            Reason::SameEnemy { enemy: 0, hurt_from: 0, hurt_to: 0, damage: 0 },
            Reason::TimeWasTheirs,
            Reason::Ahead,
            Reason::Pushing { tick: 0, speed: 0.0 },
            Reason::Alone { teammate: 0, units: 0.0 },
            Reason::TwoAngles { enemies: vec![] },
            Reason::Unused,
            Reason::Low { health: 0 },
            Reason::Running { shot: 0, speed: 0.0 },
            Reason::NoGun { weapon: "c4" },
            Reason::NoGun { weapon: "knife" },
            Reason::NoGun { weapon: "flashbang" },
            Reason::Blind { blind: 0, speed: 0.0 },
            Reason::CrosshairOff { degrees: 0.0 },
        ];
        let told = [
            CLUTCH_HOOK, HOOK, BEST_SETUP, ALSO_SETUP, RISE, KILL, GOING_DOWN, LAST_KILL, GROUP, PLANT, DEFUSE, HURT, CLUTCH, ENDED, BEST_END, WON_LATER, TOTAL, FELL, FELL_AFTER_ALL, SAVED, MISTAKE_SETUP, FAIR, EXCUSED, DEATH, KILLER, GOT_ONE,
            BOMB_LOST, TRADED, COST, THROWN, BLAMELESS, ENCORE_SETUP, BRIGHT_SETUP,
        ];
        let mut out: Vec<(Say, bool)> = told.concat().into_iter().map(|s| (s, false)).collect();
        out.extend([PRAISE, SPOTLESS, CLUTCH_PRAISE, SMALL_PRAISE, SMALL_HOOK, PICKY, SIGN_OFF, SUM_UP, NO_SECOND, BAD_HOOK, TWICE_BAD_HOOK, TWICE_BAD, BACK_TO_IT, NOBODYS_FAULT, next(None), verdict(None), why(None)].concat().into_iter().map(|s| (s, true)));
        for reason in &reasons {
            out.extend([choice(reason), plainly(reason), also(reason)].concat().into_iter().map(|s| (s, false)));
            out.extend([verdict(Some(reason)), next(Some(reason)), why(Some(reason))].concat().into_iter().map(|s| (s, true)));
        }
        out
    }

    #[test]
    fn every_slot_and_need_is_a_known_fact() {
        for (say, opinion) in templates() {
            for name in slots(say.0).chain(say.1.iter().copied()) {
                assert!(ALL_FACTS.contains(&name), "{name} in {:?}", say.0);
            }
            assert!(!opinion || (slots(say.0).count() == 0 && say.1.is_empty()), "an opinion states a fact: {:?}", say.0);
        }
    }

    /// Words that state something about the match, and the facts any of which backs them.
    const STATES: &[(&str, &[&str])] = &[
        ("headshot", &["headshot"]),
        ("first kill", &["first_kill"]),
        ("first blood", &["first_kill"]),
        ("open the round", &["first_kill"]),
        ("last one", &["last_kill", "last_alive"]),
        ("the last {group}", &["group_last"]),
        ("take them both", &["group_two"]),
        ("round won", &["won", "clutch_won", "decided"]),
        ("the round", &["round", "won", "lost", "first_kill", "fell", "decided"]),
        ("they take", &["lost"]),
        ("they still took", &["lost"]),
        ("team still won", &["won"]),
        ("somebody else had to", &["in_trouble"]),
        ("drags it back", &["in_trouble"]),
        ("round lost", &["lost"]),
        ("step out", &["stepped_out"]),
        ("stepping out", &["stepped_out"]),
        ("go looking", &["went_looking"]),
        ("trades it", &["untraded", "trade_time"]),
        ("bomb's down", &["bomb_down", "planted", "bomb_against"]),
        ("bomb's planted", &["bomb_down"]),
        ("bomb goes off", &["exploded"]),
        ("no bomb down", &["no_bomb"]),
        ("the clock does", &["ran_out"]),
        ("defuse", &["defused"]),
        ("knife", &["knife"]),
        ("you're blind", &["blind", "flashed"]),
        ("own flash", &["own_flash"]),
        ("running", &["running", "pushing"]),
        ("on the run", &["running"]),
        ("already", &["same_enemy"]),
        ("gets thrown", &["unused"]),
        ("unused", &["unused"]),
        ("got thrown", &["unused"]),
        ("your teammate falls", &["avenged"]),
        ("dropped your teammate", &["avenged"]),
        ("just you", &["versus"]),
        ("you're alone", &["versus"]),
        ("can see you", &["two_angles"]),
        ("in view of", &["two_angles"]),
        ("and you win it", &["lived"]),
        ("takes a while", &["long_rest"]),
        ("still work to do", &["long_rest"]),
        ("health left", &["health_left"]),
        ("down you go", &["death"]),
        ("dead", &["death"]),
        ("ahead", &["ahead"]),
        ("crosshair's", &["crosshair"]),
        ("bad part", &["bad_part"]),
        ("complaint", &["bad_part"]),
        ("a flash still", &["blind_kill"]),
        ("half blind", &["blind_kill"]),
        ("the bomb drops", &["bomb_lost"]),
        ("had the bomb", &["bomb_lost"]),
        ("the bomb was ticking", &["bomb_against"]),
        ("they flash you", &["flashed"]),
        ("their flash", &["flashed"]),
        ("last one left", &["last_alive"]),
        ("on your own, {", &["last_alive"]),
        ("one of them down", &["got_one"]),
        ("get one first", &["got_one"]),
        ("a teammate gets", &["trade_time"]),
        ("take one down", &["kill"]),
        ("get you", &["got_back", "fell_later", "fell_soon"]),
        ("expensive one", &["expensive"]),
        ("would save", &["could_save"]),
    ];

    #[test]
    fn what_a_template_states_is_backed_by_a_fact_it_names() {
        for (say, _) in templates().into_iter().filter(|(_, opinion)| !opinion) {
            let text = say.0.to_lowercase();
            let named: Vec<&str> = slots(say.0).chain(say.1.iter().copied()).collect();
            for (words, facts) in STATES.iter().filter(|(words, _)| text.contains(words)) {
                assert!(facts.iter().any(|f| named.contains(f)), "{:?} says {words:?} without any of {facts:?}", say.0);
            }
        }
    }

    #[test]
    fn a_line_carries_the_claims_of_every_fact_in_it() {
        let mut facts = Facts::default();
        let claim = |tick| Claim::Health { tick, player: 1, health: 5 };
        for (i, name) in ALL_FACTS.iter().enumerate() {
            facts.add(name, *name, vec![claim(i as i32)]);
        }
        for (say, _) in templates() {
            let draft = filled(&say, &facts);
            assert!(!draft.text.contains(['{', '}']), "{}", draft.text);
            for name in slots(say.0).chain(say.1.iter().copied()) {
                let i = ALL_FACTS.iter().position(|f| *f == name).expect("known");
                assert!(draft.claims.contains(&claim(i as i32)), "{name} is not claimed in {:?}", say.0);
            }
        }
    }

    #[test]
    fn the_advice_is_about_something_that_was_said() {
        let mistake = |reasons, avoidable, pressed| Mistake {
            take: 0, from: 0, to: 0, choice: 0, contact: None, stepped_out: true, death: 0, kill: 0, before: 0.5, after: 0.2, thrown: 0.0,
            reasons, avoidable, excuses: pick::Excuses { pressed, ..Default::default() },
        };
        let alone = Reason::Alone { teammate: 1, units: 2000.0 };
        assert_eq!(mistake(vec![alone.clone(), Reason::Unused], 0.6, false).lesson(), Some(&alone));
        // Someone who had to go isn't told to wait for a teammate.
        assert_eq!(mistake(vec![alone.clone()], 0.3, true).lesson(), None);
        assert_eq!(mistake(vec![alone.clone()], 0.3, false).lesson(), Some(&alone));
        // Grenades left over are no lesson, and what hardly counts isn't one either.
        assert_eq!(mistake(vec![Reason::Unused], 0.6, false).lesson(), None);
        assert_eq!(mistake(vec![alone], 0.2, false).lesson(), None);
    }

    #[test]
    fn there_is_enough_to_choose_from_for_ten_films_of_one_player() {
        assert!(PRAISE.len() >= 25 && SIGN_OFF.len() >= 25 && CLUTCH_PRAISE.len() >= 7 && SMALL_PRAISE.len() >= 8);
    }

    #[test]
    fn a_template_waits_for_its_facts_and_is_said_once() {
        let mut writer = Writer { state: 1, used: HashSet::new(), said: Vec::new() };
        let mut facts = Facts::default();
        let says: &'static [Say] = &[Say("{round} {score}", &[]), Say("{round}", &["won"])];
        facts.add("round", "three", vec![Claim::FirstKill { round: 3, tick: 1 }]);
        assert!(writer.say(says, &facts).is_none());
        facts.add("won", "", vec![Claim::FirstKill { round: 3, tick: 2 }]);
        let said = writer.say(says, &facts).expect("won");
        assert_eq!((said.text.as_str(), said.claims.len()), ("Three", 2));
        assert!(writer.say(says, &facts).is_none(), "used");
    }

    #[test]
    fn a_kill_is_not_told_in_the_words_of_the_one_before() {
        let mut facts = Facts::default();
        for name in ["kill", "weapon", "metres", "victim_place", "headshot", "gap", "after"] {
            facts.add(name, name, vec![Claim::FirstKill { round: 1, tick: 1 }]);
        }
        for state in 0..200 {
            let mut writer = Writer { state, used: HashSet::new(), said: Vec::new() };
            for _ in 0..4 {
                let before = writer.said.clone();
                let told = writer.say(KILL, &facts).expect("enough to choose from");
                assert_eq!(echoes(told.template, &before), 0, "{:?} after {before:?}", told.template);
            }
        }
        // Better the same words again than nothing at all.
        let mut writer = Writer { state: 1, used: HashSet::new(), said: vec!["You take one down. {after}."] };
        facts.0.retain(|name, _| *name == "kill");
        assert_eq!(writer.say(KILL, &facts).map(|d| d.text).as_deref(), Some("You take one down."));
    }

    #[test]
    fn remarks_go_before_details_and_the_end_of_a_round_stays() {
        let fact = |spare| Line { spare, claims: vec![Claim::RoundWon { round: 1, winner: "T".into(), player: 7, won: true }], ..Default::default() };
        let mut lines = vec![fact(0), fact(1), fact(5), Line { spare: 1, ..Default::default() }, Line::default()];
        assert_eq!(least_needed(&lines), Some(3));
        lines.remove(3);
        assert_eq!(least_needed(&lines), Some(2));
        lines.remove(2);
        // Only a film that is still too long goes without the end.
        assert_eq!(least_needed(&lines), Some(1));
        lines.remove(1);
        assert_eq!(least_needed(&lines), None);
    }

    #[test]
    fn too_much_to_say_is_cut_from_what_can_be_spared() {
        let of = |words: usize, spare| Written { line: Line { spoken: "word ".repeat(words), ..Default::default() }, spare };
        let kept = trimmed(vec![of(100, 0), of(30, 1), of(30, 3), of(10, 0)]);
        assert_eq!(kept.iter().map(|l| words::count(&l.spoken)).collect::<Vec<_>>(), [100, 30, 10]);
    }

    /// A round the hero wins as a CT with a kill, and an enemy still alive.
    fn round(defused: Option<i32>) -> Take {
        let mut take = crate::edit::tests::take(&[5000]);
        let state = |player| State { player, x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, health: 100, blinded: false, weapon: None, gear: Default::default() };
        let replay = &mut take.replay;
        replay.players = [(7, Side::Ct), (8, Side::T), (9, Side::T)].map(|(steamid, side)| Player { steamid, name: String::new(), side }).into();
        replay.frames = vec![Frame { tick: 0, states: [0, 1, 2].map(state).into() }];
        let planted = replay.end_tick - (replay.timers.bomb_seconds * replay.tickrate) as i32 + 16;
        let bomb = |tick, action| Bomb { tick, action, x: 0.0, y: 0.0, z: 0.0 };
        replay.bomb = [Some(bomb(planted, BombAction::Planted)), defused.map(|tick| bomb(tick, BombAction::Defused))].into_iter().flatten().collect();
        replay.winner = Some(if defused.is_some() { Side::Ct } else { Side::T });
        take
    }

    fn film(defused: Option<i32>, mistake: Option<Mistake>) -> Moments {
        let (take, mut lost) = (round(defused), round(defused));
        let beat = Beat { tick: 5000, act: Act::Kill(0), since: 4990, before: 0.3, after: 0.6 };
        let best = Best { take: 0, from: 4700, to: 5200, beats: vec![beat], won: take.replay.winner == Some(Side::Ct), clutch: None, fell: None, contested_defuse: false };
        // There the hero is the one who dies.
        lost.replay.kills.iter_mut().for_each(|k| (k.killer, k.victim) = (Some(1), 0));
        Moments { hero: 7, takes: vec![take, lost], best: Some(best), lesser: None, mistake, encore: None, scores: vec![(1, 2), (3, 4)] }
    }

    #[test]
    fn a_bomb_defused_in_the_last_moment_did_not_go_off() {
        let goes_off = |defused| write(&film(defused, None), &HashSet::new()).lines.iter().any(|l| ENDED.iter().any(|s| s.0 == l.template));
        assert!(goes_off(None));
        assert!(!goes_off(Some(6200)));
    }

    #[test]
    fn the_title_blames_nobody_when_the_coach_does_not() {
        let alone = Reason::Alone { teammate: 2, units: 2000.0 };
        let mistake = Mistake {
            take: 1, from: 4700, to: 5200, choice: 4900, contact: None, stepped_out: false, death: 5000, kill: 0, before: 0.6, after: 0.3, thrown: 0.0,
            reasons: vec![alone.clone()], avoidable: 0.6, excuses: Default::default(),
        };
        let moments = film(None, Some(mistake));
        assert_eq!(write(&moments, &HashSet::new()).second, Second::ToFix);
        // None of the words for it are true while they are heard.
        let unfit = choice(&alone).iter().map(|s| s.0).collect();
        let script = write(&moments, &unfit);
        assert_eq!(script.second, Second::Hurt);
        assert!(script.lines.iter().any(|l| BLAMELESS.iter().any(|s| s.0 == l.template)));
        assert_eq!(write(&film(None, None), &HashSet::new()).second, Second::Good);
    }
}
