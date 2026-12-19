#![cfg(feature = "controllers")]

use std::fs;
use std::path::PathBuf;

use seamless::controller::{
    send_led_feedback, ControlTrigger, HidInput, JogScreen, JogScreenVendor, LuaSandbox,
    MappingAction, MappingFile, MappingStore, MidiInput, MidiMessage, ScriptAction, ScriptEvent,
    VirtualHidBackend, VirtualMidiBackend,
};

fn temp_mapping_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "seamless-phase5-{label}-{}.json",
        std::process::id()
    ))
}

#[test]
fn ddj400_virtual_midi_learn_persistence_hot_reload_and_led() {
    let path = temp_mapping_path("ddj400");
    let _ = fs::remove_file(&path);

    let backend = VirtualMidiBackend::new(&["DDJ-400", "Virtuel"]);
    let inbox = backend.inbox();
    let outbox = backend.outbox();
    let mut midi = MidiInput::new(Box::new(backend));
    assert!(midi.list_ports().iter().any(|port| port == "DDJ-400"));
    midi.open("DDJ-400").expect("port DDJ-400");

    let mut store = MappingStore::load_or_default(path.clone()).expect("mapping");
    let note = MidiMessage::NoteOn {
        channel: 0,
        note: 11,
        velocity: 127,
    };
    store
        .arm_learn(MappingAction::DeckPlay(0))
        .expect("learn armé");
    inbox.lock().expect("inbox").push_back(note);
    let incoming = midi.poll();
    assert_eq!(incoming, vec![note]);
    let action = store.handle_message(&incoming[0]).expect("learn");
    assert_eq!(action, Some(MappingAction::DeckPlay(0)));

    let reloaded = MappingStore::load_or_default(path.clone()).expect("reload mapping");
    assert_eq!(
        reloaded.mapping().action_for(&note),
        Some(MappingAction::DeckPlay(0))
    );

    let mut updated = MappingFile::new();
    updated
        .bind(
            ControlTrigger::Cc {
                channel: 0,
                controller: 7,
            },
            MappingAction::FxSetParam {
                slot: 1,
                amount: 0.5,
            },
        )
        .expect("bind");
    updated.save(&path).expect("save mapping");
    assert!(store.reload_if_changed().expect("hot reload"));
    let cc = MidiMessage::ControlChange {
        channel: 0,
        controller: 7,
        value: 64,
    };
    assert_eq!(
        store.mapping().action_for(&cc),
        Some(MappingAction::FxSetParam {
            slot: 1,
            amount: 0.5
        })
    );

    send_led_feedback(&mut midi, 0, 11, true).expect("LED on");
    send_led_feedback(&mut midi, 0, 11, false).expect("LED off");
    let sent = outbox.lock().expect("outbox").clone();
    assert_eq!(sent.len(), 2);
    assert!(matches!(
        sent[0],
        MidiMessage::NoteOn {
            channel: 0,
            note: 11,
            velocity: 127
        }
    ));
    assert!(matches!(
        sent[1],
        MidiMessage::NoteOff {
            channel: 0,
            note: 11,
            velocity: 0
        }
    ));

    let _ = fs::remove_file(&path);
}

#[test]
fn jog_screens_roundtrip_for_pioneer_denon_and_numark() {
    for vendor in JogScreenVendor::ALL {
        for deck in 0..4 {
            let screen = JogScreen::new(
                vendor,
                deck,
                "Titre test",
                "Artiste test",
                128.0,
                12.345,
                deck % 2 == 0,
            );
            let encoded = screen.encode();
            assert!(!encoded.is_empty());
            assert!(encoded.len() <= 256);
            assert_eq!(JogScreen::decode(vendor, &encoded), Some(screen.clone()));
            let text = screen.display_text();
            assert!(text.contains("Titre test"));
            assert!(text.contains("Artiste test"));
        }
    }
}

#[test]
fn virtual_hid_reports_are_decoded() {
    let backend = VirtualHidBackend::new(&["hidraw-DDJ-400", "hidraw-other"]);
    let inbox = backend.inbox();
    let mut hid = HidInput::new(Box::new(backend));
    assert_eq!(hid.list_devices().len(), 2);
    hid.open("hidraw-DDJ-400").expect("open HID");
    inbox
        .lock()
        .expect("inbox")
        .push_back(vec![1, 5, 0x12, 0x34]);
    let events = hid.poll_events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].report_id, 1);
    assert_eq!(events[0].control, 5);
    assert_eq!(events[0].value, 0x1234);
}

#[test]
fn lua_sandbox_maps_virtual_controller_events_and_blocks_dangerous_globals() {
    let sandbox = LuaSandbox::new(30_000).expect("sandbox");
    sandbox
        .execute(
            "sécurité",
            "assert(os == nil and io == nil and package == nil and debug == nil \
             and dofile == nil and loadfile == nil and require == nil)",
        )
        .expect("globals dangereux retirés");
    sandbox
        .execute(
            "mapping",
            r#"
function on_event(e)
  if e.kind == "note" and e.control == 11 then
    deck.play(e.deck or 0)
  elseif e.kind == "cc" and e.control == 7 then
    deck.setPitch(e.deck or 0, (e.value - 64) / 16)
  elseif e.kind == "note" and e.control == 36 then
    sampler.trigger(2, 5)
  elseif e.kind == "cc" and e.control == 20 then
    fx.setParam(0, e.value / 127)
  end
end
"#,
        )
        .expect("script mapping");

    assert!(sandbox
        .dispatch_event(&ScriptEvent::MidiNote {
            channel: 0,
            note: 11,
            velocity: 127,
            deck: Some(2),
        })
        .expect("dispatch note"));
    assert!(sandbox
        .dispatch_event(&ScriptEvent::MidiCc {
            channel: 0,
            controller: 7,
            value: 80,
            deck: Some(2),
        })
        .expect("dispatch cc pitch"));
    assert!(sandbox
        .dispatch_event(&ScriptEvent::MidiNote {
            channel: 0,
            note: 36,
            velocity: 100,
            deck: None,
        })
        .expect("dispatch sample"));
    assert!(sandbox
        .dispatch_event(&ScriptEvent::MidiCc {
            channel: 0,
            controller: 20,
            value: 64,
            deck: None,
        })
        .expect("dispatch fx"));

    let actions = sandbox.take_actions();
    assert_eq!(actions.len(), 4);
    assert_eq!(actions[0], ScriptAction::DeckPlay(2));
    assert_eq!(actions[1], ScriptAction::DeckSetPitch(2, 1.0));
    assert_eq!(actions[2], ScriptAction::SamplerTrigger(2, 5));
    match &actions[3] {
        ScriptAction::FxSetParam(slot, amount) => {
            assert_eq!(*slot, 0);
            assert!((*amount - 64.0 / 127.0).abs() < 1e-5);
        }
        other => panic!("action FX inattendue : {other:?}"),
    }

    let quota = LuaSandbox::new(5_000).expect("sandbox quota");
    let error = quota
        .execute("boucle infinie", "while true do end")
        .expect_err("boucle infinie bloquée");
    assert!(
        error.to_string().contains("quota") || error.to_string().contains("instructions"),
        "erreur quota inattendue : {error}"
    );
}
