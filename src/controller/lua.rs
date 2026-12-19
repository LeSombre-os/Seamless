//! Bac à sable Lua 5.4 (mlua, vendored, licence MIT).
//!
//! Les scripts ne reçoivent ni `os`, ni `io`, ni `package`, ni `debug`, ni
//! `dofile`/`loadfile`/`load`/`require`. Chaque exécution est limitée par un
//! quota d'instructions ; les actions sont accumulées dans un tampon hors
//! callback audio et prélevées par l'appelant.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{HookTriggers, Lua, Table, Value, VmState};

use super::ControllerError;

/// Action demandée par un script Lua.
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptAction {
    /// Lecture d'un deck `0..4`.
    DeckPlay(usize),
    /// Pause d'un deck `0..4`.
    DeckPause(usize),
    /// Arrêt d'un deck `0..4`.
    DeckStop(usize),
    /// Pitch en demi-tons borné `-24..24`.
    DeckSetPitch(usize, f32),
    /// Déplacement absolu en secondes (borné à ≥ 0).
    DeckSeek(usize, f64),
    /// Activation/désactivation de boucle.
    DeckLoop(usize, bool),
    /// Paramètre d'effet (`slot` `0..3`, `amount` `0..1`).
    FxSetParam(usize, f32),
    /// Déclenchement sampler (`bank` `0..8`, `pad` `0..16`).
    SamplerTrigger(usize, usize),
}

/// Événement contrôleur transmis au gestionnaire Lua `on_event`.
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptEvent {
    /// Note MIDI.
    MidiNote {
        /// Canal `0..16`.
        channel: u8,
        /// Note `0..128`.
        note: u8,
        /// Vélocité `0..128`.
        velocity: u8,
        /// Deck ciblé éventuel (`0..4`).
        deck: Option<usize>,
    },
    /// Contrôleur continu.
    MidiCc {
        /// Canal `0..16`.
        channel: u8,
        /// Contrôleur `0..128`.
        controller: u8,
        /// Valeur `0..128`.
        value: u8,
        /// Deck ciblé éventuel (`0..4`).
        deck: Option<usize>,
    },
}

/// Bac à sable Lua avec quota d'instructions et API DJ restreinte.
pub struct LuaSandbox {
    lua: Lua,
    actions: Rc<RefCell<Vec<ScriptAction>>>,
    instructions: Rc<RefCell<u64>>,
    instruction_limit: u64,
}

impl LuaSandbox {
    /// Crée un bac à sable en retirant les globals dangereux et en installant
    /// les tables `deck`, `fx`, `sampler` ainsi que le quota d'instructions.
    ///
    /// Les numéros de deck sont `0..4` (A=0, B=1, C=2, D=3) et sont bornés.
    pub fn new(instruction_limit: u64) -> Result<Self, ControllerError> {
        let lua = Lua::new();
        let actions = Rc::new(RefCell::new(Vec::new()));
        let instructions = Rc::new(RefCell::new(0_u64));
        let limit = instruction_limit.max(1_000);

        let globals = lua.globals();
        for name in [
            "os",
            "io",
            "package",
            "debug",
            "dofile",
            "loadfile",
            "load",
            "require",
            "coroutine",
        ] {
            globals.set(name, Value::Nil).map_err(lua_error)?;
        }
        if let Ok(string) = globals.get::<Table>("string") {
            let _ = string.set("dump", Value::Nil);
        }

        let deck = lua.create_table().map_err(lua_error)?;
        Self::install_deck_api(&lua, &deck, Rc::clone(&actions))?;
        globals.set("deck", deck).map_err(lua_error)?;

        let fx = lua.create_table().map_err(lua_error)?;
        {
            let actions = Rc::clone(&actions);
            let set_param = lua
                .create_function(move |_, (slot, amount): (usize, f32)| {
                    actions.borrow_mut().push(ScriptAction::FxSetParam(
                        slot.min(2),
                        amount.clamp(0.0, 1.0),
                    ));
                    Ok(())
                })
                .map_err(lua_error)?;
            fx.set("setParam", set_param).map_err(lua_error)?;
        }
        globals.set("fx", fx).map_err(lua_error)?;

        let sampler = lua.create_table().map_err(lua_error)?;
        {
            let actions = Rc::clone(&actions);
            let trigger = lua
                .create_function(move |_, (bank, pad): (usize, usize)| {
                    actions
                        .borrow_mut()
                        .push(ScriptAction::SamplerTrigger(bank.min(7), pad.min(15)));
                    Ok(())
                })
                .map_err(lua_error)?;
            sampler.set("trigger", trigger).map_err(lua_error)?;
        }
        globals.set("sampler", sampler).map_err(lua_error)?;

        let instructions_for_hook = Rc::clone(&instructions);
        lua.set_hook(
            HookTriggers::new().every_nth_instruction(1_000),
            move |_lua, _debug| {
                let mut count = instructions_for_hook.borrow_mut();
                *count = count.saturating_add(1_000);
                if *count > limit {
                    Err(mlua::Error::RuntimeError(
                        "quota d'instructions dépassé".into(),
                    ))
                } else {
                    Ok(VmState::Continue)
                }
            },
        )
        .map_err(lua_error)?;

        Ok(Self {
            lua,
            actions,
            instructions,
            instruction_limit: limit,
        })
    }

    fn deck_index(index: Option<usize>) -> usize {
        index.unwrap_or(0).min(3)
    }

    fn install_deck_api(
        lua: &Lua,
        deck: &Table,
        actions: Rc<RefCell<Vec<ScriptAction>>>,
    ) -> Result<(), ControllerError> {
        {
            let actions = Rc::clone(&actions);
            let play = lua
                .create_function(move |_, index: Option<usize>| {
                    actions
                        .borrow_mut()
                        .push(ScriptAction::DeckPlay(Self::deck_index(index)));
                    Ok(())
                })
                .map_err(lua_error)?;
            deck.set("play", play).map_err(lua_error)?;
        }
        {
            let actions = Rc::clone(&actions);
            let pause = lua
                .create_function(move |_, index: Option<usize>| {
                    actions
                        .borrow_mut()
                        .push(ScriptAction::DeckPause(Self::deck_index(index)));
                    Ok(())
                })
                .map_err(lua_error)?;
            deck.set("pause", pause).map_err(lua_error)?;
        }
        {
            let actions = Rc::clone(&actions);
            let stop = lua
                .create_function(move |_, index: Option<usize>| {
                    actions
                        .borrow_mut()
                        .push(ScriptAction::DeckStop(Self::deck_index(index)));
                    Ok(())
                })
                .map_err(lua_error)?;
            deck.set("stop", stop).map_err(lua_error)?;
        }
        {
            let actions = Rc::clone(&actions);
            let set_pitch = lua
                .create_function(move |_, (index, semitones): (Option<usize>, f32)| {
                    actions.borrow_mut().push(ScriptAction::DeckSetPitch(
                        Self::deck_index(index),
                        semitones.clamp(-24.0, 24.0),
                    ));
                    Ok(())
                })
                .map_err(lua_error)?;
            deck.set("setPitch", set_pitch).map_err(lua_error)?;
        }
        {
            let actions = Rc::clone(&actions);
            let seek = lua
                .create_function(move |_, (index, seconds): (Option<usize>, f64)| {
                    actions.borrow_mut().push(ScriptAction::DeckSeek(
                        Self::deck_index(index),
                        seconds.max(0.0),
                    ));
                    Ok(())
                })
                .map_err(lua_error)?;
            deck.set("seek", seek).map_err(lua_error)?;
        }
        {
            let actions = Rc::clone(&actions);
            let toggle_loop = lua
                .create_function(move |_, (index, enabled): (Option<usize>, bool)| {
                    actions
                        .borrow_mut()
                        .push(ScriptAction::DeckLoop(Self::deck_index(index), enabled));
                    Ok(())
                })
                .map_err(lua_error)?;
            deck.set("loop", toggle_loop).map_err(lua_error)?;
        }
        Ok(())
    }

    /// Exécute un script Lua sous quota, après remise à zéro du compteur.
    pub fn execute(&self, name: &str, source: &str) -> Result<(), ControllerError> {
        *self.instructions.borrow_mut() = 0;
        self.lua
            .load(source)
            .set_name(name)
            .exec()
            .map_err(lua_error)
    }

    /// Appelle le global Lua `on_event(event)` s'il est défini.
    ///
    /// Retourne `Ok(false)` si aucun gestionnaire n'est défini.
    pub fn dispatch_event(&self, event: &ScriptEvent) -> Result<bool, ControllerError> {
        *self.instructions.borrow_mut() = 0;
        let globals = self.lua.globals();
        let handler: Value = globals.get("on_event").map_err(lua_error)?;
        let Value::Function(handler) = handler else {
            return Ok(false);
        };
        let table = self.lua.create_table().map_err(lua_error)?;
        match event {
            ScriptEvent::MidiNote {
                channel,
                note,
                velocity,
                deck,
            } => {
                table.set("kind", "note").map_err(lua_error)?;
                table.set("channel", *channel).map_err(lua_error)?;
                table.set("control", *note).map_err(lua_error)?;
                table.set("value", *velocity).map_err(lua_error)?;
                table
                    .set("deck", deck.map(|value| value as i64))
                    .map_err(lua_error)?;
            }
            ScriptEvent::MidiCc {
                channel,
                controller,
                value,
                deck,
            } => {
                table.set("kind", "cc").map_err(lua_error)?;
                table.set("channel", *channel).map_err(lua_error)?;
                table.set("control", *controller).map_err(lua_error)?;
                table.set("value", *value).map_err(lua_error)?;
                table
                    .set("deck", deck.map(|value| value as i64))
                    .map_err(lua_error)?;
            }
        }
        handler.call::<()>(table).map_err(lua_error)?;
        Ok(true)
    }

    /// Préleve les actions accumulées depuis le dernier appel.
    pub fn take_actions(&self) -> Vec<ScriptAction> {
        std::mem::take(&mut *self.actions.borrow_mut())
    }

    /// Quota d'instructions configuré.
    pub fn instruction_limit(&self) -> u64 {
        self.instruction_limit
    }
}

fn lua_error(error: mlua::Error) -> ControllerError {
    ControllerError::Lua(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_removes_dangerous_globals() {
        let sandbox = LuaSandbox::new(50_000).expect("sandbox");
        sandbox
            .execute(
                "sandbox",
                r#"
                assert(os == nil)
                assert(io == nil)
                assert(package == nil)
                assert(debug == nil)
                assert(dofile == nil)
                assert(loadfile == nil)
                assert(load == nil)
                assert(require == nil)
                assert(coroutine == nil)
                assert(type(deck.play) == "function")
                assert(type(fx.setParam) == "function")
                assert(type(sampler.trigger) == "function")
                "#,
            )
            .expect("script sûr");
        assert!(sandbox
            .execute("interdit", "os.execute('echo interdit')")
            .is_err());
    }

    #[test]
    fn instruction_quota_stops_infinite_loop() {
        let sandbox = LuaSandbox::new(5_000).expect("sandbox");
        let error = sandbox
            .execute("boucle", "while true do end")
            .expect_err("boucle infinie");
        assert!(error.to_string().contains("quota"), "{error}");
        assert_eq!(sandbox.instruction_limit(), 5_000);
        sandbox
            .execute("apres", "deck.play(1)")
            .expect("le sable reste utilisable");
        assert_eq!(sandbox.take_actions(), vec![ScriptAction::DeckPlay(1)]);
    }

    #[test]
    fn script_maps_virtual_controller_events_to_actions() {
        let sandbox = LuaSandbox::new(100_000).expect("sandbox");
        sandbox
            .execute(
                "mapping",
                r#"
                function on_event(e)
                    if e.kind == "note" and e.control == 11 then
                        deck.play(0)
                    elseif e.kind == "note" and e.control == 12 then
                        deck.pause(e.deck or 0)
                        deck.stop(e.deck or 0)
                    elseif e.kind == "cc" and e.control == 7 then
                        deck.setPitch(e.deck or 0, (e.value - 64) / 16)
                    elseif e.kind == "cc" and e.control == 20 then
                        fx.setParam(0, e.value / 127)
                    elseif e.kind == "note" and e.control == 36 then
                        sampler.trigger(2, 5)
                    end
                end
                "#,
            )
            .expect("mapping Lua");
        assert!(sandbox
            .dispatch_event(&ScriptEvent::MidiNote {
                channel: 0,
                note: 11,
                velocity: 127,
                deck: None,
            })
            .expect("note play"));
        assert!(sandbox
            .dispatch_event(&ScriptEvent::MidiNote {
                channel: 0,
                note: 12,
                velocity: 100,
                deck: Some(2),
            })
            .expect("note pause"));
        assert!(sandbox
            .dispatch_event(&ScriptEvent::MidiCc {
                channel: 0,
                controller: 7,
                value: 80,
                deck: Some(2),
            })
            .expect("cc pitch"));
        assert!(sandbox
            .dispatch_event(&ScriptEvent::MidiCc {
                channel: 0,
                controller: 20,
                value: 64,
                deck: None,
            })
            .expect("cc fx"));
        assert!(sandbox
            .dispatch_event(&ScriptEvent::MidiNote {
                channel: 0,
                note: 36,
                velocity: 90,
                deck: None,
            })
            .expect("note sampler"));
        let actions = sandbox.take_actions();
        assert_eq!(actions.len(), 6);
        assert_eq!(actions[0], ScriptAction::DeckPlay(0));
        assert_eq!(actions[1], ScriptAction::DeckPause(2));
        assert_eq!(actions[2], ScriptAction::DeckStop(2));
        assert!(
            matches!(actions[3], ScriptAction::DeckSetPitch(2, pitch) if (pitch - 1.0).abs() < 1e-6)
        );
        assert!(
            matches!(actions[4], ScriptAction::FxSetParam(0, amount) if (amount - 64.0 / 127.0).abs() < 1e-6)
        );
        assert_eq!(actions[5], ScriptAction::SamplerTrigger(2, 5));
        assert!(sandbox.take_actions().is_empty());
        let _ = sandbox
            .dispatch_event(&ScriptEvent::MidiCc {
                channel: 1,
                controller: 1,
                value: 1,
                deck: None,
            })
            .expect("cc ignoré");
        assert!(sandbox.take_actions().is_empty());
    }

    #[test]
    fn api_clamps_indices_and_values() {
        let sandbox = LuaSandbox::new(20_000).expect("sandbox");
        sandbox
            .execute(
                "bornes",
                r#"
                deck.play(99)
                deck.pause()
                deck.stop(42)
                deck.setPitch(9, 99)
                deck.seek(2, -5)
                deck.loop(3, true)
                fx.setParam(99, 5)
                sampler.trigger(99, 99)
                "#,
            )
            .expect("bornes");
        assert_eq!(
            sandbox.take_actions(),
            vec![
                ScriptAction::DeckPlay(3),
                ScriptAction::DeckPause(0),
                ScriptAction::DeckStop(3),
                ScriptAction::DeckSetPitch(3, 24.0),
                ScriptAction::DeckSeek(2, 0.0),
                ScriptAction::DeckLoop(3, true),
                ScriptAction::FxSetParam(2, 1.0),
                ScriptAction::SamplerTrigger(7, 15),
            ]
        );
        assert!(!sandbox
            .dispatch_event(&ScriptEvent::MidiNote {
                channel: 0,
                note: 1,
                velocity: 1,
                deck: None,
            })
            .expect("sans handler"));
    }
}
