//! What Finale's percussion note types sound as.

/// The General MIDI drum key of a percussion note type, as its
/// `percussionNoteCode` states it.
///
/// Finale's own list gives a key only to the plain form of most instruments. A
/// stroke, a roll or a size without one takes the key of the instrument it
/// belongs to. A type with no key on that path (the rhythm cue, a siren) has
/// none here.
///
/// The types, their keys and which instrument each belongs to are facts from
/// `musxdom`'s copy of the list Finale ships (MIT, Robert G. Patterson).
#[rustfmt::skip] // One line per drum.
pub(crate) fn general_midi_key(note_type: i32) -> Option<u8> {
    // The bits above count the copies of one type within a map.
    let key = match note_type & 0xFFF {
        76 => 28, // whip
        463 => 29, // scratch push
        464 => 30, // scratch pull
        256 | 275 | 317 => 31, // stick click
        461 => 32, // metronome click
        462 => 34, // metronome bell
        13 | 77 | 80..=83 | 86..=87 | 219 | 474 => 35, // bass drum
        2 | 218 | 359..=361 | 500..=502 => 36, // kick drum
        3 | 78..=79 | 84..=85 | 230 | 246 | 249..=250 | 261 | 268..=270 | 475 => 37, // snare cross stick
        1 | 73 | 236 | 238..=245 | 247..=248 | 251..=253 | 255 | 257..=260 | 262..=267 | 271..=272 | 274 | 277..=282 | 458 | 512..=514 => 38, // snare drum
        22 | 234 | 454 => 39, // hand clap
        23 => 40, // electric snare drum
        29 => 41, // floor tom 2
        15 | 114 | 116..=117 | 194 => 42, // hi-hat closed
        28 | 430 => 43, // floor tom 1
        16 => 44, // hi-hat foot
        27 | 215 | 223 | 307..=314 | 319 | 340..=342 | 386..=391 | 428..=429 | 431 | 498..=499 => 45, // low tom
        14 | 112..=113 | 115 | 276 => 46, // hi-hat open
        26 | 214 | 299..=306 | 318 | 322 | 395 | 426..=427 => 47, // low-mid tom
        25 | 213 | 291..=298 | 321 | 323..=324 | 326..=329 | 337..=339 | 394 | 407 | 424..=425 => 48, // high-mid tom
        4 | 88..=108 | 110 | 118..=120 | 123..=124 | 127..=134 | 139..=141 | 153..=159 | 164..=193 | 195..=198 | 200..=205 | 220 | 227 | 229 | 231 | 516..=517 => 49, // crash cymbal
        24 | 212 | 283..=290 | 320 | 325 | 330..=331 | 334..=336 | 392..=393 | 396 | 406 | 408 | 422..=423 => 50, // high tom
        18 | 109 | 111 | 121..=122 | 125 | 150..=151 | 199 | 206..=210 | 216 => 51, // ride cymbal
        17 | 126 | 135..=138 | 142..=149 | 152 | 160..=163 | 211 => 52, // china cymbal
        20 => 53, // ride bell
        7 | 66..=67 | 434..=439 | 452 | 460 | 481..=484 | 489 | 511 => 54, // tambourine
        21 => 55, // splash cymbal
        6 | 48..=58 | 366..=367 | 470 => 56, // cowbell
        5 => 57, // crash cymbal 2
        12 | 345 => 58, // vibra slap
        19 => 59, // ride cymbal 2
        32 | 350..=351 | 503 => 60, // high bongo
        33 | 352..=353 => 61, // low bongo
        37 | 343 | 418 | 447 | 450 => 62, // conga dead stroke
        36 | 344 | 368..=377 | 402 | 417 | 419 | 421 | 440 | 448 => 63, // conga
        38 | 378..=381 | 403 | 420 | 441 | 449 => 64, // tumba
        44 | 442..=444 | 465 | 467..=468 | 476..=480 | 490..=497 => 65, // high timbale
        45 | 466 | 469 => 66, // low timbale
        30 | 75 | 332 | 346..=347 | 445..=446 | 456 | 504 | 507 => 67, // high agogo
        31 | 333 | 348..=349 | 457 | 505..=506 => 68, // low agogo
        34 | 355..=358 | 397 | 410..=414 | 508..=510 => 69, // cabasa
        43 | 72 | 404..=405 | 409 => 70, // maracas
        47 | 225 => 71, // whistle short
        46 | 224 | 226 | 451 => 72, // whistle long
        42 => 73, // guiro short
        41 | 71 | 398..=401 | 471..=473 => 74, // guiro long
        35 => 75, // claves
        10 | 68 => 76, // high woodblock
        11 | 69 | 459 | 518..=521 => 77, // low woodblock
        39 | 385 | 432 => 78, // cuica high
        40 | 433 => 79, // cuica low
        8 => 80, // triangle mute
        9 => 81, // triangle open
        59..=65 | 222 | 455 => 82, // shaker
        74 => 83, // sleigh bells
        70 => 84, // bell tree
        362..=365 => 85, // castanets
        416 => 86, // surdu dead stroke
        415 => 87, // surdu
        254 | 273 => 91, // snare drum rod
        237 => 93, // snare drum brush
        // Finale's custom types: one for each key its named types leave free
        // below 35 and from 82 up, and more with no key.
        custom @ 3968..=4002 => custom - 3968,
        custom @ 4003..=4048 => custom - 3921,
        _ => return None,
    };
    u8::try_from(key).ok()
}

#[cfg(test)]
mod tests {
    use super::general_midi_key;

    #[test]
    fn a_note_type_sounds_as_its_own_key_or_its_instruments() {
        let keys = |types: &[i32]| -> Vec<Option<u8>> {
            types.iter().map(|&code| general_midi_key(code)).collect()
        };
        // A snare, its roll, a second copy of it, and a rhythm cue.
        assert_eq!(
            keys(&[1, 277, 0x1001, 235]),
            [Some(38), Some(38), Some(38), None]
        );
        // Custom types skip the keys of the named ones.
        assert_eq!(
            keys(&[3968, 4002, 4003, 4048, 4049, 4095]),
            [Some(0), Some(34), Some(82), Some(127), None, None]
        );
    }
}
