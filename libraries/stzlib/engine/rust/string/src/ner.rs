//! Part H of STRING-SPLIT-01: named-entity recognition, ported from `engine/src/string/ner.zig` and its bridge in
//! `ring_bridge_string.zig` (ring_StringNamedEntitiesList) at stzlib 9f08c4dec.
//!
//! The classical rule-based NER that composes the layers below it: the words (UAX #29, word_break.zig) are POS-tagged
//! (pos.rs), the maximal runs of proper nouns (NNP, NNPS) are chunked -- a connector ("of", "de", "van", ...) between
//! two proper nouns joins them -- and each chunk is classified: a title before it or at its head ("President",
//! "dr") makes a PERSON and is dropped from the text; else an organization keyword or a known organization in the
//! chunk, or the whole chunk a known organization, makes an ORGANIZATION; the whole chunk a known place, a LOCATION;
//! its first word a known first name, a PERSON; else an ENTITY. The gazetteers (ner_firstnames.txt, ner_places.txt,
//! ner_orgs.txt, all lower case) are compiled in as ner.zig embeds them and read on first use, once for the process
//! (Zig's file-level `g_*` vars), in a `OnceLock`. Each entity is answered as "text" 0x01 "TYPE", the entities joined
//! by NUL bytes; the text is the source's bytes from the first kept word to the last word of the chunk.
//!
//! Differences from the Zig, in part H's report: the words and the chunk text are ASCII-lowercased at any length,
//! where Zig lowers into 128 bytes (a word) and 256 bytes (a chunk text) and compares a longer one as written. No
//! answer differs: the longest entry of the three gazetteers is 39 bytes and of the word lists 14, so a text past
//! either buffer matches nothing either way.

use crate::ascii;
use crate::core::StzString;
use crate::pos;
use crate::word_break::WordIter;
use std::collections::HashSet;
use std::sync::OnceLock;

const FIRSTNAMES_DATA: &[u8] = include_bytes!("../../../src/string/data/ner_firstnames.txt");
const PLACES_DATA: &[u8] = include_bytes!("../../../src/string/data/ner_places.txt");
const ORGS_DATA: &[u8] = include_bytes!("../../../src/string/data/ner_orgs.txt");

struct Sets {
    firstnames: HashSet<&'static [u8]>,
    places: HashSet<&'static [u8]>,
    orgs: HashSet<&'static [u8]>,
}

static SETS: OnceLock<Sets> = OnceLock::new();

/// ner.zig's loadSet: each line, its trailing CRs trimmed, when not empty.
fn load_set(data: &'static [u8]) -> HashSet<&'static [u8]> {
    let mut set = HashSet::new();
    for raw in data.split(|&b| b == b'\n') {
        let mut end = raw.len();
        while end > 0 && raw[end - 1] == b'\r' {
            end -= 1;
        }
        if end > 0 {
            set.insert(&raw[..end]);
        }
    }
    set
}

fn sets() -> &'static Sets {
    SETS.get_or_init(|| Sets { firstnames: load_set(FIRSTNAMES_DATA), places: load_set(PLACES_DATA), orgs: load_set(ORGS_DATA) })
}

fn eq_any(w: &[u8], list: &[&[u8]]) -> bool {
    list.contains(&w)
}

const TITLES: &[&[u8]] = &[
    b"mr", b"mrs", b"ms", b"miss", b"mister", b"sir", b"madam", b"madame", b"dr", b"prof", b"professor", b"president",
    b"vice-president", b"senator", b"governor", b"mayor", b"king", b"queen", b"prince", b"princess", b"lady", b"lord",
    b"duke", b"duchess", b"captain", b"colonel", b"general", b"major", b"sergeant", b"lieutenant", b"admiral", b"rev",
    b"reverend", b"father", b"saint", b"st", b"pope", b"emperor", b"chancellor", b"premier", b"minister", b"secretary",
    b"judge", b"justice", b"chairman", b"ceo",
];

const ORG_KEYWORDS: &[&[u8]] = &[
    b"inc", b"corp", b"corporation", b"ltd", b"limited", b"llc", b"co", b"company", b"group", b"holdings", b"university",
    b"college", b"institute", b"school", b"academy", b"association", b"foundation", b"society", b"club", b"council",
    b"committee", b"ministry", b"department", b"bureau", b"agency", b"commission", b"party", b"bank", b"airlines",
    b"airways", b"motors", b"systems", b"technologies", b"partners", b"associates", b"industries", b"enterprises",
    b"international", b"national", b"federation", b"union", b"league", b"organization", b"organisation",
];

/// Name particles and "of" only -- not "and", "&" or "the", which would merge separate entities.
const CONNECTORS: &[&[u8]] = &[b"of", b"de", b"van", b"der", b"di", b"da", b"la", b"le", b"bin", b"al"];

fn is_title(w: &[u8]) -> bool {
    eq_any(w, TITLES)
}

fn is_org_keyword(w: &[u8]) -> bool {
    eq_any(w, ORG_KEYWORDS)
}

fn is_connector(w: &[u8]) -> bool {
    eq_any(w, CONNECTORS)
}

fn is_proper(tag: &[u8]) -> bool {
    tag == b"NNP" || tag == b"NNPS"
}

/// ASCII-lowercased, whole (Zig keeps a text longer than its buffer as written).
fn lower(w: &[u8]) -> Vec<u8> {
    w.iter().map(|&c| ascii::lower(c)).collect()
}

/// One entity: "text" 0x01 "TYPE", after a NUL when it is not the first.
fn emit(out: &mut Vec<u8>, first: &mut bool, text: &[u8], typ: &[u8]) {
    if !*first {
        out.push(0);
    }
    out.extend_from_slice(text);
    out.push(0x01);
    out.extend_from_slice(typ);
    *first = false;
}

/// `str_named_entities`, which the list native stzenginestringnamedentitieslist calls (its items joined by NUL bytes, as the Zig answers them)
///
/// The named entities in the order of the text, each "text" 0x01 "TYPE"; an empty string for the null handle or a
/// text with no entity.
pub fn str_named_entities(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return Some(StzString::new()) };
    let g = sets();
    let src = s.slice();

    let spans: Vec<(usize, usize)> = WordIter::new(&src).map(|sp| (sp.start, sp.end)).collect();
    let toks: Vec<&[u8]> = spans.iter().map(|&(a, b)| &src[a..b]).collect();
    let n = toks.len();
    if n == 0 {
        return Some(StzString::new());
    }
    let tags = pos::tag_tokens(&toks);

    let mut out = Vec::new();
    let mut first = true;
    let mut i = 0;
    while i < n {
        if !is_proper(tags[i]) {
            i += 1;
            continue;
        }
        // extend the proper-noun chunk, allowing connectors between NNPs
        let mut last = i;
        let mut j = i;
        while j + 1 < n {
            if is_proper(tags[j + 1]) {
                j += 1;
                last = j;
            } else if is_connector(&lower(toks[j + 1])) && j + 2 < n && is_proper(tags[j + 2]) {
                j += 2;
                last = j;
            } else {
                break;
            }
        }
        // a title before the chunk, or absorbed as its leading word(s), makes a PERSON; the title leaves the text
        let mut was_title = i > 0 && is_title(&lower(toks[i - 1]));
        let mut estart = i;
        while estart <= last && is_title(&lower(toks[estart])) {
            estart += 1;
            was_title = true;
        }
        if estart > last {
            // the chunk was only titles, no name
            i = last + 1;
            continue;
        }
        let text = &src[spans[estart].0..spans[last].1];

        let typ: &[u8] = if was_title {
            b"PERSON"
        } else if (estart..=last).any(|k| {
            let w = lower(toks[k]);
            is_org_keyword(&w) || g.orgs.contains(w.as_slice())
        }) {
            // an organization keyword anywhere in the chunk, or a known organization
            b"ORGANIZATION"
        } else if g.orgs.contains(lower(text).as_slice()) {
            // a multi-word organization name
            b"ORGANIZATION"
        } else if g.places.contains(lower(text).as_slice()) {
            b"LOCATION"
        } else if g.firstnames.contains(lower(toks[estart]).as_slice()) {
            b"PERSON"
        } else {
            b"ENTITY"
        };
        emit(&mut out, &mut first, text, typ);
        i = last + 1;
    }
    Some(StzString::from_vec(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entities(text: &str) -> Vec<Vec<u8>> {
        let s = StzString::from_vec(text.as_bytes().to_vec());
        let v = str_named_entities(Some(&s)).expect("a string").to_vec();
        if v.is_empty() { Vec::new() } else { v.split(|&b| b == 0).map(<[u8]>::to_vec).collect() }
    }

    fn ent(text: &str, typ: &str) -> Vec<u8> {
        let mut v = text.as_bytes().to_vec();
        v.push(1);
        v.extend_from_slice(typ.as_bytes());
        v
    }

    // ner.zig: test "ner classifies person/org/location"
    #[test]
    fn ner_classifies_person_org_location() {
        let s = StzString::from_vec(b"Barack Obama visited Google in France".to_vec());
        let r = str_named_entities(Some(&s)).expect("a string").to_vec();
        assert!(r.windows(19).any(|w| w == b"Barack Obama\x01PERSON"));
        assert!(r.windows(15).any(|w| w == b"France\x01LOCATION"));
    }

    // the guard's scenes H33 and H34, worked out by hand from the dictionary tags and the gazetteers
    #[test]
    fn the_rules_classify_by_hand() {
        assert_eq!(
            entities("Barack Obama visited Google in France"),
            vec![ent("Barack Obama", "PERSON"), ent("Google", "ORGANIZATION"), ent("France", "LOCATION")]
        );
        assert_eq!(entities("He said John Smith was in Paris"), vec![ent("John Smith", "PERSON"), ent("Paris", "LOCATION")]);
        assert_eq!(entities("It was President Bush"), vec![ent("Bush", "PERSON")]);
        assert_eq!(entities("the president Bush"), vec![ent("Bush", "PERSON")]);
        assert_eq!(entities("He said Bush"), vec![ent("Bush", "ENTITY")]);
        assert_eq!(entities("Bank Of America"), vec![ent("Bank Of America", "ORGANIZATION")]);
        assert_eq!(entities("It was New York"), vec![ent("New York", "LOCATION")]);
        assert_eq!(entities("He said IBM"), vec![ent("IBM", "ORGANIZATION")]);
        assert!(entities("the President said").is_empty());
        assert_eq!(entities("Sir John"), vec![ent("John", "PERSON")]);
        assert_eq!(entities("Paris and London"), vec![ent("Paris", "LOCATION"), ent("London", "LOCATION")]);
        assert_eq!(entities("John  Smith"), vec![ent("John  Smith", "PERSON")]);
        assert!(entities("he said it").is_empty());
        assert!(entities("").is_empty());
        assert_eq!(str_named_entities(None).expect("a string").size(), 0);
        let many = vec!["John"; 60].join(" ");
        assert_eq!(entities(&many), vec![ent(&many, "PERSON")]);
    }
}
