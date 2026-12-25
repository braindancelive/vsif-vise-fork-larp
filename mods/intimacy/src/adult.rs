//! Fork: the one adults-only check. Nobody becomes a partner, gets a Flirt, is undressed or enters a scene
//! unless the game's own data says human and adult. It has no switch, and any answer that is missing is a no.
//!
//! What is read (game 1.0.2.1), after hot-cofvie 1.4.0 `plugin/core_engine.inl` (GPL-3.0-or-later), whose
//! model test comes from viper-mods/mod-appearance-menu (GPL-3.0-or-later):
//! - the model is a human species (same test as the game's IS_PED_HUMAN);
//! - the model has a rig that is not one of the two children's rigs, and the children's flag is clear;
//! - the person's age class, the number the game's own variation filter compares, is one of the grown
//!   ones, 2..=5. The game takes a value it does not know as class 3; here it is a no. Jason and Lucia are only asked for the model tests, as there.

use std::sync::Mutex;

use crate::rva::{
    ENT_HANDLE_OFF, ENT_MODEL_INFO_OFF, JASON_MODEL_KEY, LUCIA_MODEL_KEY, MI_KEY64_OFF, MI_SPECIES_OFF,
    PED_SPECIES_HUMAN, is_ped_live, is_valid_ptr, lookup_model_record, model_record_by_number, ped_req_info, rd,
};

pub(crate) const MI_RIG_OFF: usize = 0x128;
pub(crate) const MI_AGE_FLAGS_OFF: usize = 0x296;
pub(crate) const REQ_INFO_AGE_CLASS_OFF: usize = 0x148;
const CHILD_FLAG: u8 = 1;
const CHILD_RIGS: [u32; 2] = [0x4B81_4698, 0x26C2_DCED];
/// Refused by name as well, whatever the data says. The last two are in this game version; the others are
/// children's names that a later version could bring.
pub(crate) const REFUSED_MODELS: [u64; 11] = [
    0xEA64_BD33_9FBE_D457,
    0xABF0_7798_8651_8A80,
    0x180F_4A1F_CBA6_71D1,
    0x1E06_57D1_8FEC_FD68,
    0x6203_A091_1EC9_ED9F,
    0x7A7C_3587_77E1_65AC,
    0xD107_33BE_EE09_DDD1,
    0x6F31_987F_FD40_73CA,
    0xEE46_24AD_49E2_A916,
    0xFF2C_0BAF_F73F_3582,
    0xC109_B0FC_FA93_4AE2,
];

/// Why the answer is no.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    Gone,
    Changed,
    NoModelData,
    NotHuman,
    RefusedModel,
    ChildRig,
    ChildFlag,
    NoPersonData,
    ChildClass,
    /// A number the game's filter does not know.
    UnknownClass,
}

impl No {
    /// The data was missing, as opposed to saying no.
    pub fn missing(self) -> bool {
        matches!(self, Self::Gone | Self::Changed | Self::NoModelData | Self::NoPersonData | Self::UnknownClass)
    }
}

/// Someone who passed, with what is needed to tell later that it is still the same person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Person {
    pub ped: usize,
    pub handle: u32,
    model: u64,
}

impl Person {
    /// The same person, still there and still allowed. Never looks for anyone else.
    pub fn still(&self, gate: &'static str) -> Option<usize> {
        let r = check(self.ped).and_then(|p| if p == *self { Ok(p) } else { Err(No::Changed) });
        if let Err(no) = r {
            refuse(gate, self.ped, self.handle, self.model, no);
        }
        r.ok().map(|p| p.ped)
    }
}

/// The model tests on a `CPedModelInfo`; gives back its key.
fn check_record(rec: usize) -> Result<u64, No> {
    if !is_valid_ptr(rec) {
        return Err(No::NoModelData);
    }
    let (key, species, rig, flags) = unsafe {
        (
            rd::<u64>(rec + MI_KEY64_OFF).filter(|&k| k != 0).ok_or(No::NoModelData)?,
            rd::<u32>(rec + MI_SPECIES_OFF).ok_or(No::NoModelData)?,
            rd::<u32>(rec + MI_RIG_OFF).filter(|&r| r != 0).ok_or(No::NoModelData)?,
            rd::<u8>(rec + MI_AGE_FLAGS_OFF).ok_or(No::NoModelData)?,
        )
    };
    if REFUSED_MODELS.contains(&key) {
        Err(No::RefusedModel)
    } else if species != 0 && species != PED_SPECIES_HUMAN {
        Err(No::NotHuman)
    } else if CHILD_RIGS.contains(&rig) {
        Err(No::ChildRig)
    } else if flags & CHILD_FLAG != 0 {
        Err(No::ChildFlag)
    } else {
        Ok(key)
    }
}

/// The whole check for someone in the world.
pub fn check(ped: usize) -> Result<Person, No> {
    if !is_ped_live(ped) {
        return Err(No::Gone);
    }
    let rec = unsafe { rd::<usize>(ped + ENT_MODEL_INFO_OFF) }.ok_or(No::NoModelData)?;
    let handle = unsafe { rd::<u32>(ped + ENT_HANDLE_OFF) }.ok_or(No::Gone)?;
    let model = check_record(rec)?;
    if model != JASON_MODEL_KEY && model != LUCIA_MODEL_KEY {
        let class = ped_req_info(ped)
            .and_then(|i| unsafe { rd::<u32>(i + REQ_INFO_AGE_CLASS_OFF) })
            .ok_or(No::NoPersonData)?;
        note_class(model, class);
        match class {
            2..=5 => {}
            1 => return Err(No::ChildClass),
            _ => return Err(No::UnknownClass),
        }
    }
    Ok(Person { ped, handle, model })
}

/// The check at an entry point: a refusal is one line in the log and nothing else.
pub fn pin(ped: usize, gate: &'static str) -> Option<Person> {
    match check(ped) {
        Ok(p) => Some(p),
        Err(no) => {
            let handle = crate::rva::entity_handle(ped).unwrap_or(0);
            refuse(gate, ped, handle, crate::rva::ped_model_key64(ped).unwrap_or(0), no);
            None
        }
    }
}

pub fn ok(ped: usize, gate: &'static str) -> bool {
    pin(ped, gate).is_some()
}

/// For someone already with the player: true when the data now says no. Data that is missing for a moment
/// (she is far away) does not end it; every order and scene is checked again on its own.
pub fn says_no(ped: usize, gate: &'static str) -> bool {
    check(ped).is_err_and(|no| !no.missing()) && !ok(ped, gate)
}

/// The model tests alone, for a person who is being made and has no data of their own yet.
pub fn ped_model_ok(ped: usize, gate: &'static str) -> bool {
    let rec = if is_ped_live(ped) { unsafe { rd::<usize>(ped + ENT_MODEL_INFO_OFF) } } else { None };
    record_ok(rec, ped, 0, gate)
}

pub fn model_number_ok(number: u32, gate: &'static str) -> bool {
    record_ok(model_record_by_number(number), 0, u64::from(number), gate)
}

/// Before a person is asked for by model key.
pub fn model_key_ok(key: u64, gate: &'static str) -> bool {
    if REFUSED_MODELS.contains(&key) {
        refuse(gate, 0, 0, key, No::RefusedModel);
        return false;
    }
    // Not in the table yet: the check when the person is made decides.
    lookup_model_record(key).is_none_or(|rec| record_ok(Some(rec), 0, key, gate))
}

fn record_ok(rec: Option<usize>, ped: usize, model: u64, gate: &'static str) -> bool {
    match rec.ok_or(No::NoModelData).and_then(check_record) {
        Ok(_) => true,
        Err(no) => {
            let key = rec.and_then(|r| unsafe { rd::<u64>(r + MI_KEY64_OFF) }).unwrap_or(model);
            refuse(gate, ped, 0, key, no);
            false
        }
    }
}

const SAID_MAX: usize = 256;
static SAID: Mutex<Vec<(&'static str, usize, u32, u64, No)>> = Mutex::new(Vec::new());
static CLASSES: Mutex<Vec<(u64, u32)>> = Mutex::new(Vec::new());

/// Once per person, place and reason: the scans ask several times a second.
fn refuse(gate: &'static str, ped: usize, handle: u32, model: u64, no: No) {
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    let entry = (gate, ped, handle, model, no);
    if said.contains(&entry) {
        return;
    }
    if said.len() >= SAID_MAX {
        said.clear();
    }
    said.push(entry);
    tracing::info!("intimacy/adult: refused at {gate}: {no:?} (ped={ped:#x}, handle={handle:#x}, model={model:#018x})");
}

/// The class read for each model, once: what tells in game whether the field is the right one.
fn note_class(model: u64, class: u32) {
    let mut seen = CLASSES.lock().unwrap_or_else(|e| e.into_inner());
    if seen.contains(&(model, class)) || seen.len() >= SAID_MAX {
        return;
    }
    seen.push((model, class));
    tracing::info!("intimacy/adult: model {model:#018x} has age class {class}");
}

#[cfg(test)]
pub(crate) fn refusals() -> Vec<(&'static str, No)> {
    SAID.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|e| (e.0, e.4)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Vec3;
    use crate::sim::{self, Call, Data};
    use crate::pack::StripLevel;
    use crate::undress::{FemaleNudeProfile, MaleNudeProfile};

    fn refused_at(gate: &str) -> bool {
        refusals().iter().any(|r| r.0 == gate)
    }
    fn forget() {
        SAID.lock().unwrap().clear();
    }

    #[test]
    fn only_a_clear_adult_human_passes() {
        sim::isolated("adult::tests::only_a_clear_adult_human_passes", || {
            let her = sim::ped(1);
            assert!(ok(her, "t") && ok(sim::ped(0), "t"));
            for class in [2, 3, 4, 5] {
                sim::set_class(1, class);
                assert!(ok(her, "t"));
            }
            assert!(refusals().is_empty());
            for (data, no) in [
                (Data::ChildClass, No::ChildClass),
                (Data::ChildFlag, No::ChildFlag),
                (Data::ChildRig(CHILD_RIGS[0]), No::ChildRig),
                (Data::ChildRig(CHILD_RIGS[1]), No::ChildRig),
                (Data::RefusedModel, No::RefusedModel),
                (Data::Animal, No::NotHuman),
                (Data::NoPerson, No::NoPersonData),
                (Data::NoRig, No::NoModelData),
                (Data::NoModel, No::NoModelData),
            ] {
                sim::set_data(1, data);
                assert_eq!(check(her), Err(no), "{data:?}");
                assert_eq!(says_no(her, "t"), !no.missing());
            }
            sim::set_data(1, Data::Adult);
            for class in [0, 6, 255, u32::MAX] {
                sim::set_class(1, class);
                assert_eq!(check(her), Err(No::UnknownClass));
                assert!(!ok(her, "t") && !says_no(her, "t"));
            }
            sim::set_class(1, 3);
            assert!(ok(her, "t"));
            sim::set_present(1, false);
            assert_eq!(check(her), Err(No::Gone));
            assert_eq!(check(0), Err(No::Gone));
            // Asked every tick, said once.
            forget();
            for _ in 0..50 {
                ok(her, "t");
            }
            assert_eq!(refusals().len(), 1);
        });
    }

    #[test]
    fn every_way_in_turns_away_whoever_does_not_pass() {
        sim::isolated("adult::tests::every_way_in_turns_away_whoever_does_not_pass", || {
            let (jason, her) = (sim::ped(0), sim::ped(1));
            let look = FemaleNudeProfile::lucia_default();
            let near = || crate::rva::find_nearest_ped(jason, Vec3::new(0.0, 0.0, 5.0), 10.0).map(|p| p.0);
            let scene = |a, b| crate::start_scene(
                a, b, false, Vec3::ZERO, 0.0, false, crate::OutfitChoice::Auto, None, None, None, None,
            );

            // An adult gets through all of them (there are no scene packs here, so the scene itself stops later).
            assert_eq!(near(), Some(her));
            assert!(!scene(jason, her));
            crate::undress::register_ped_nude_profile(her, look);
            assert!(crate::undress::queued_for(her).2);
            crate::undress::clear_ped_nude_profile(her);
            assert!(unsafe { crate::rva::spawn_world_ped_stock_locked(1, Vec3::ZERO, 0.0, None) }.is_none());
            assert!(sim::take_calls().contains(&Call::Create(1)));
            assert!(refusals().is_empty(), "{:?}", refusals());

            for data in sim::REFUSED {
                forget();
                sim::set_data(1, data);
                assert_eq!(near(), None, "{data:?}");
                assert!(!scene(jason, her) && refused_at("scene start"), "{data:?}");
                forget();
                assert!(!scene(her, jason) && refused_at("scene start"), "{data:?}");
                for level in [StripLevel::Bikini, StripLevel::Top, StripLevel::Full] {
                    crate::undress::request_strip(her, level, true);
                    crate::undress::request_strip(her, level, false);
                }
                assert_eq!(unsafe { crate::undress::apply_contact_outfit_locked(her, &[], &[]) }, Err(9));
                // Someone who is only missing the body component may be one just made: her model decides.
                if data != Data::NoPerson && data != Data::ChildClass {
                    crate::undress::register_ped_nude_profile(her, look);
                    crate::undress::register_ped_male_nude_profile(her, MaleNudeProfile::tan_latino());
                }
                assert_eq!(crate::undress::queued_for(her), (0, false, false), "{data:?}");
                crate::bootycall::request_adopt_live_companion(her, "x", false);
                assert!(refused_at("companion"), "{data:?}");
                let mut f = crate::street_follow::Follow::new();
                sim::take_calls();
                unsafe { crate::street_follow::pump_locked(&mut f, 1_000, jason, her, Vec3::ZERO, 9.0, None, None) };
                assert!(sim::take_calls().is_empty() && refused_at("street follow"));
                assert!(pin(her, "partner dialog").is_none());

                if !matches!(data, Data::NoPerson | Data::ChildClass | Data::NoModel) {
                    sim::set_model(data);
                    assert!(unsafe { crate::rva::spawn_world_ped_stock_locked(1, Vec3::ZERO, 0.0, None) }.is_none());
                    assert!(!sim::take_calls().contains(&Call::Create(1)), "{data:?} was made");
                    assert!(refused_at("person creation"));
                    if data != Data::RefusedModel {
                        assert!(!model_key_ok(sim::HER_KEY, "phone date"));
                    }
                    sim::set_model(Data::Adult);
                }
            }
            assert!(REFUSED_MODELS.iter().all(|&k| !model_key_ok(k, "phone date")));
        });
    }

    #[test]
    fn the_dialog_keeps_its_person_and_never_takes_another() {
        sim::isolated("adult::tests::the_dialog_keeps_its_person_and_never_takes_another", || {
            let her = sim::ped(1);
            let open = || {
                crate::native_ui::dismiss_kitchen_choice_modal();
                sim::set_data(1, Data::Adult);
                sim::set_present(1, true);
                crate::native_ui::open_kitchen_choice_modal(pin(her, "t").unwrap(), false);
            };
            open();
            // Somebody else comes nearer: it is still her.
            sim::set_present(2, true);
            sim::set_pos(2, 0.5);
            assert_eq!(crate::native_ui::take_partner(), Some(her));
            assert_eq!(crate::native_ui::take_partner(), None, "used once");
            open();
            sim::set_present(1, false);
            assert_eq!(crate::native_ui::take_partner(), None, "gone");
            open();
            sim::reuse_slot(1);
            assert_eq!(crate::native_ui::take_partner(), None, "somebody else in her place");
            for data in sim::REFUSED {
                open();
                sim::set_data(1, data);
                assert_eq!(crate::native_ui::take_partner(), None, "{data:?}");
            }
        });
    }

    #[test]
    fn nobody_we_offer_is_a_refused_model() {
        let kat = crate::pester::PESTER_PROFILES.iter().filter(|p| REFUSED_MODELS.contains(&p.model_key)).count();
        assert_eq!(kat, 1, "Kat's card is the only one, and the deck passes it over");
        assert!(crate::pester::PESTER_MALE_PROFILES.iter().all(|p| !REFUSED_MODELS.contains(&p.model_key)));
        for src in [include_str!("fappages.rs"), include_str!("phone.rs"), include_str!("escort.rs"), include_str!("bootycall.rs")] {
            let src = src.replace('_', "").to_uppercase();
            for k in REFUSED_MODELS {
                assert!(!src.contains(&format!("{k:016X}")));
            }
        }
    }

    /// Reads the sources: a new way to pick, make, undress or put someone in a scene has to be added here,
    /// and so has to be looked at.
    #[test]
    fn no_way_in_skips_the_check() {
        const FILES: [(&str, &str); 13] = [
            ("focus", include_str!("focus.rs")),
            ("lib", include_str!("lib.rs")),
            ("rva", include_str!("rva.rs")),
            ("undress", include_str!("undress.rs")),
            ("bootycall", include_str!("bootycall.rs")),
            ("flirt", include_str!("flirt.rs")),
            ("escort", include_str!("escort.rs")),
            ("strip_club", include_str!("strip_club.rs")),
            ("street_follow", include_str!("street_follow.rs")),
            ("native_ui", include_str!("native_ui.rs")),
            ("mandy_sink", include_str!("mandy_sink.rs")),
            ("pester", include_str!("pester.rs")),
            ("fappages", include_str!("fappages.rs")),
        ];
        let body = |file: &str| {
            let src = FILES.iter().find(|f| f.0 == file).unwrap().1;
            let tests = src.match_indices("#[cfg(test)]\nmod ").find(|(i, _)| src[i + 13..].lines().next().unwrap().ends_with('{'));
            &src[..tests.map_or(src.len(), |t| t.0)]
        };
        let of = |file: &str, name: &str| {
            let src = body(file);
            let at = src.find(&format!("fn {name}(")).unwrap_or_else(|| panic!("{file}::{name} is gone"));
            let end = src[at..].find("\n}\n").unwrap();
            &src[at..at + end]
        };
        // Every place that must ask, and how many times.
        for (file, name, gate, times) in [
            ("lib", "start_scene", "adult::ok(actor", 2),
            ("lib", "switch_stage", "adult::ok(actor", 2),
            ("lib", "tick_frame", "native_ui::take_partner()", 1),
            ("lib", "tick_frame", "adult::pin(ped, \"partner dialog\")", 1),
            ("rva", "find_nearest_ped", "adult::ok(", 1),
            ("rva", "spawn_world_ped_stock_locked", "adult::model_number_ok(", 1),
            ("undress", "request_strip", "adult::ok(", 1),
            ("undress", "register_ped_nude_profile", "adult::ped_model_ok(", 1),
            ("undress", "register_ped_male_nude_profile", "adult::ped_model_ok(", 1),
            ("undress", "apply_contact_outfit_locked", "adult::ok(", 1),
            ("undress", "put_pieces_atomic_locked", "adult::ok(", 1),
            ("undress", "enforce_keep_stripped", "adult::ok(", 1),
            ("undress", "pump_one_locked", "adult::ok(", 2),
            ("flirt", "tick_frame", "adult::ok(", 1),
            ("flirt", "pump_script_thread_locked", "adult::ok(", 2),
            ("bootycall", "request_start_companion", "adult::model_key_ok(", 1),
            ("bootycall", "request_adopt_live_companion", "adult::ok(", 1),
            ("bootycall", "tick_frame", "adult::pin(", 1),
            ("bootycall", "spend_time_with", "adult::pin(", 1),
            ("focus", "look_locked", "adult::pin(", 1),
            ("focus", "tick_at", ".still(", 1),
            ("focus", "tick_at", "take_partner()", 1),
            ("bootycall", "tick_frame", "adult::ok(", 1),
            ("bootycall", "pump_script_thread_locked", "adult::ok(", 2),
            ("bootycall", "pump_script_thread_locked", "adult::says_no(", 2),
            ("escort", "scan_passing_male_client", "adult::ok(", 1),
            ("strip_club", "scan_nearest_club_patron", "adult::ok(", 1),
            ("strip_club", "start_apartment_lap_dance", "adult::ok(", 1),
            ("street_follow", "pump_locked", "adult::ok(", 1),
            ("mandy_sink", "poll_pending_modal", "adult::pin(", 1),
        ] {
            assert_eq!(of(file, name).matches(gate).count(), times, "{file}::{name} must ask with {gate}");
        }
        assert_eq!(body("strip_club").matches("adult::ok(").count(), 4);
        assert_eq!(body("mandy_sink").matches("adult::pin(").count(), 2);
        // The dialog's answer never looks for anybody.
        let answer = &of("lib", "tick_frame");
        let answer = &answer[answer.find("take_choice()").unwrap()..];
        let answer = &answer[..answer.find("is_modal_open()").unwrap()];
        assert!(!answer.contains("find_nearest_ped") && !answer.contains("find_mandy_near"));
        // How many places do each of these. One more means one more way in.
        for (what, times) in [
            ("find_nearest_ped(player,", 2),
            ("find_mandy_near(player,", 5),
            ("spawn_world_ped_stock_locked(model_idx", 2),
            ("for_each_live_ped(", 16),
            ("skeleton::set_stage(", 2),
            ("request_start_companion(", 2),
            ("request_adopt_live_companion(", 2),
        ] {
            let n: usize = FILES.iter().map(|f| body(f.0).matches(what).count()).sum();
            assert_eq!(n, times, "`{what}` is used in a new place: does it ask?");
        }
    }
}
