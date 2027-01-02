// Copyright (C) 2026 gogogo453
// SPDX-License-Identifier: AGPL-3.0-only

//! What the drop policy (`explorer/drop_policy.rs`) says of files dragged over the terminal: their
//! paths are inserted, whatever the keys and the button, and nothing happens to the files. Which
//! of them have a path the shell can use is seen as they are let go (`Panel::insert_paths`).

use crate::explorer::drop_policy::{
    Allowed, DropDecision, DropInput, Highlight, Label, Op, Source,
};
use crate::platform::DropEffect;

pub(crate) fn decide(input: &DropInput<'_>) -> DropDecision {
    let Allowed { copy, links, .. } = input.allowed;
    let takes = match input.source {
        Source::Files | Source::Shelf => true,
        // Files an archive manager extracts to the temp folder for the drop are gone after it. It
        // lets no shortcut be made to them, as File Explorer does for a file that is there to stay.
        Source::External => !input.payload.in_temp || links,
        // These have no path, or one in the Recycle Bin.
        Source::Virtual
        | Source::Shell
        | Source::Recycled
        | Source::Favorite
        | Source::Tab { .. } => false,
    };
    // The cursor shows a shortcut, or a copy where the program allows none. Never a move.
    let shown = match (links, copy) {
        (true, _) => Some(DropEffect::Link),
        (false, true) => Some(DropEffect::Copy),
        (false, false) => None,
    };
    let shown = shown.filter(|_| takes);
    DropDecision {
        op: shown.map_or(Op::Nothing, |_| Op::InsertPaths),
        accepts: shown.is_some(),
        ole_effect: shown,
        highlight: shown.map_or(Highlight::Off, |_| Highlight::Into),
        label: Some(shown.map_or(Label::NoTarget, |_| Label::InsertPaths)),
        keys_matter: false,
        spring: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::explorer::drop_policy::{
        Button, DragDefault, Folders, Keys, Payload, Target, Zone, decide as policy,
    };

    fn drag(source: Source) -> DropInput<'static> {
        DropInput {
            source,
            payload: Payload {
                count: 1,
                folders: Folders::NotAll,
                in_temp: false,
                gives_icon: false,
                volume: None,
            },
            allowed: Allowed::ALL,
            target: Target::Terminal,
            zone: Zone::Middle,
            dest: None,
            keys: Keys::default(),
            button: Button::Left,
            drag_default: DragDefault::Explorer,
        }
    }

    #[test]
    fn files_are_only_named_whatever_the_keys() {
        let keys = |ctrl, shift, alt| Keys { ctrl, shift, alt };
        for source in [Source::Files, Source::Shelf, Source::External] {
            for keys in [
                keys(false, false, false),
                keys(true, false, false),
                keys(false, true, false),
                keys(true, true, false),
                keys(false, false, true),
            ] {
                for button in [Button::Left, Button::Right, Button::Touch] {
                    let input = DropInput {
                        keys,
                        button,
                        ..drag(source)
                    };
                    let decision = policy(&input);
                    assert_eq!(decision.op, Op::InsertPaths, "{input:?}");
                    assert!(decision.accepts);
                    assert_eq!(decision.ole_effect, Some(DropEffect::Link));
                    assert_eq!(decision.highlight, Highlight::Into);
                }
            }
        }
    }

    #[test]
    fn what_has_no_path_to_stay_isnt_taken() {
        for source in [
            Source::Virtual,
            Source::Shell,
            Source::Recycled,
            Source::Tab { folder: true },
        ] {
            assert!(!policy(&drag(source)).accepts, "{source:?}");
        }
        let mut extracted = drag(Source::External);
        extracted.payload.in_temp = true;
        // A file in the temp folder, dragged from File Explorer, is there to stay.
        assert!(policy(&extracted).accepts);
        extracted.allowed = Allowed::COPY;
        assert!(!policy(&extracted).accepts);
    }

    #[test]
    fn a_program_is_never_told_of_a_move() {
        let only = |copy, moves| DropInput {
            allowed: Allowed {
                copy,
                moves,
                links: false,
            },
            ..drag(Source::External)
        };
        assert_eq!(policy(&only(true, true)).ole_effect, Some(DropEffect::Copy));
        assert!(!policy(&only(false, true)).accepts);
    }

    #[test]
    fn the_cards_line_is_translated() {
        for locale in arke_lang::codes() {
            let key = Label::InsertPaths.key();
            let text = t!(key, locale = locale).into_owned();
            assert!(!text.is_empty() && !text.contains(key), "{locale}");
        }
    }
}
