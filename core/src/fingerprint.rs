//! Short human-verifiable fingerprints.
//!
//! Two of them, for two different jobs:
//!
//! * [`pair_words`] — the three words both devices show during approval
//!   ("blue · otter · 41"). Derived from both public keys and a random number
//!   from each side, exchanged so that neither side can steer the result. A man
//!   in the middle cannot make both screens agree except by luck.
//! * [`key_groups`] — this device's own key, shown in Settings
//!   ("7F3A · 91C2 · 0B6E · D44F"), so the user can eyeball it against another
//!   device's record.

const CONTEXT_PAIR: &[u8] = b"copycat pair fingerprint v2";
const CONTEXT_COMMIT: &[u8] = b"copycat pair commitment v2";
const CONTEXT_KEY: &[u8] = b"copycat key fingerprint v1";

/// The asking device's promise to use `nonce`, sent before it has seen the other
/// side's. Binding both keys stops the promise being replayed to anyone else.
pub fn pair_commitment(asker: &[u8; 32], answerer: &[u8; 32], nonce: &[u8; 32]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(CONTEXT_COMMIT);
    hasher.update(asker);
    hasher.update(answerer);
    hasher.update(nonce);
    *hasher.finalize().as_bytes()
}

/// The three words shown on both screens during approval.
///
/// The keys alone are not enough: they are public, and with only 18.6 bits of
/// words an attacker could generate keys offline until both screens agreed. The
/// nonces come from an exchange (see [`crate::transport::offer_join`]) in which
/// each side is bound to its own before it learns the other's.
pub fn pair_words(
    asker: &[u8; 32],
    answerer: &[u8; 32],
    asker_nonce: &[u8; 32],
    answerer_nonce: &[u8; 32],
) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(CONTEXT_PAIR);
    hasher.update(asker);
    hasher.update(answerer);
    hasher.update(asker_nonce);
    hasher.update(answerer_nonce);
    let d = hasher.finalize();
    let d = d.as_bytes();

    // 18.6 bits (32 × 128 × 100): a 1-in-400k shot per exchange, and
    // [`crate::sync`] limits how many exchanges anyone gets.
    // Limitation: widen the wordlists if that ever feels thin.
    let color = COLORS[d[0] as usize % COLORS.len()];
    let animal = ANIMALS[d[1] as usize % ANIMALS.len()];
    let number = u16::from_be_bytes([d[2], d[3]]) % 100;

    format!("{color} · {animal} · {number:02}")
}

/// This key as four groups of four uppercase hex digits.
pub fn key_groups(public_key: &[u8; 32]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(CONTEXT_KEY);
    hasher.update(public_key);
    let d = hasher.finalize();

    d.as_bytes()[..8]
        .chunks(2)
        .map(|p| format!("{:02X}{:02X}", p[0], p[1]))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Short, distinct, unambiguous when read aloud.
const COLORS: [&str; 32] = [
    "amber", "aqua", "azure", "beige", "black", "blue", "bronze", "brown", "coral", "cream",
    "crimson", "cyan", "gold", "green", "grey", "indigo", "ivory", "jade", "lime", "magenta",
    "maroon", "mint", "navy", "olive", "orange", "peach", "pink", "plum", "purple", "red", "teal",
    "violet",
];

const ANIMALS: [&str; 128] = [
    "alpaca",
    "ant",
    "ape",
    "badger",
    "bat",
    "bear",
    "beaver",
    "bee",
    "bison",
    "boar",
    "bull",
    "camel",
    "carp",
    "cat",
    "cobra",
    "condor",
    "cow",
    "coyote",
    "crab",
    "crane",
    "cricket",
    "crow",
    "deer",
    "dingo",
    "dog",
    "dolphin",
    "donkey",
    "dove",
    "duck",
    "eagle",
    "eel",
    "elk",
    "falcon",
    "ferret",
    "finch",
    "fish",
    "flamingo",
    "fox",
    "frog",
    "gecko",
    "gibbon",
    "goat",
    "goose",
    "gopher",
    "gorilla",
    "grouse",
    "hare",
    "hawk",
    "hedgehog",
    "heron",
    "horse",
    "hyena",
    "ibex",
    "iguana",
    "impala",
    "jackal",
    "jaguar",
    "jay",
    "kiwi",
    "koala",
    "lemur",
    "leopard",
    "lion",
    "lizard",
    "llama",
    "lobster",
    "lynx",
    "macaw",
    "magpie",
    "mantis",
    "marmot",
    "mole",
    "mongoose",
    "monkey",
    "moose",
    "mouse",
    "mule",
    "narwhal",
    "newt",
    "ocelot",
    "octopus",
    "orca",
    "oryx",
    "osprey",
    "otter",
    "owl",
    "ox",
    "panda",
    "panther",
    "parrot",
    "peacock",
    "pelican",
    "penguin",
    "pigeon",
    "pony",
    "porcupine",
    "possum",
    "puffin",
    "puma",
    "quail",
    "rabbit",
    "raccoon",
    "ram",
    "raven",
    "rhino",
    "robin",
    "salmon",
    "seal",
    "shark",
    "sheep",
    "skunk",
    "sloth",
    "snail",
    "sparrow",
    "spider",
    "squid",
    "stork",
    "swan",
    "tapir",
    "tiger",
    "toad",
    "tortoise",
    "trout",
    "turkey",
    "walrus",
    "weasel",
    "whale",
    "wolf",
];
