# Todo Phase 5 — Matériel : MIDI/HID, Lua sandboxé, DVS

- **Date** : 2026-12-19
- **Branche** : `V2`
- **Référence** : `docs/SPEC-V2.md` Phase 5, `docs/roadmap.md`.
- **Règle** : les validations réelles (matériel DDJ-400, LEDs, écrans, carte
  phono, latence, CPU) restent `[ ]` tant qu'elles ne sont pas mesurées.

## 1. 5.1 MIDI/HID et mapping — fait localement (automatisé, backend virtuel)

- [x] `src/controller/midi.rs` : parseur/encodeur MIDI (Note On/Off, CC,
  Pitch Bend), trait `MidiBackend`, backend virtuel mémoire et `MidiInput`.
- [x] `src/controller/hid.rs` : trait `HidBackend`, parseur de rapports HID et
  backend virtuel `VirtualHidBackend` avec `HidInput`.
- [x] `src/controller/mapping.rs` : mapping JSON versionné (`version: 1`),
  liaison trigger → action (deck, FX, sampler, script), sauvegarde/chargement et
  hot-reload par `reload_if_changed` (taille/date) ou `reload`.
- [x] MIDI Learn persistant : `arm_learn`, capture du prochain message et
  sauvegarde immédiate dans le fichier de mapping ; rechargement vérifié par
  test d'intégration.
- [x] LED feedback MIDI OUT : `send_led_feedback` (Note On 127 / Note Off 0)
  vérifié dans la sortie du backend virtuel.
- [x] Écrans jogwheel : encodage/décodage de trames locales et `display_text`
  pour Pioneer, Denon et Numark.
- [x] Test d'intégration DDJ-400 virtuel
  (`tests/controller_phase5.rs`) : port MIDI, Note/CC → actions, Learn
  persistant, hot-reload, LED, HID, écrans 3 marques.
- [x] UI : panneau « Contrôleurs » (backend virtuel, simulation MIDI/HID,
  Learn, LED, écrans, DVS synthétique, script Lua).
- [ ] Backends matériels réels `midir`/`hidapi` non activés par défaut : la CI
  Linux n'installe pas `libudev`, aucun matériel n'est présent ; l'intégration
  exige un ADR et des tests manuels matériels (ADR-017).
- [ ] Validation réelle : DDJ-400 physique (notes/CC/jog), LEDs et écrans
  physiques Pioneer/Denon/Numark, latence et absence de messages perdus.

## 2. 5.2 Lua 5.4 sandboxé — fait localement (automatisé)

- [x] `src/controller/lua.rs` : `mlua 0.12.3` (Lua 5.4, `lua54`, `vendored`,
  licence MIT — ADR-016).
- [x] Globals dangereux retirés : `os`, `io`, `package`, `debug`, `dofile`,
  `loadfile`, `load`, `require`, `coroutine`, `string.dump` (vérifié par test).
- [x] API exposée : `deck.play/pause/stop/setPitch/seek/loop`,
  `fx.setParam`, `sampler.trigger` avec bornage des indices/valeurs.
- [x] Quota d'instructions via hook Lua toutes les 1 000 instructions ; une
  boucle infinie est interrompue par erreur (test automatisé).
- [x] Les actions du script (`ScriptAction`) sont accumulées hors callback
  audio et consommées par l'UI/le moteur.
- [x] Test d'intégration : script `on_event` mappe des événements contrôleur
  virtuels vers les actions attendues.
- [ ] Validation réelle : script utilisateur long, latence d'interprétation et
  comportement sur bibliothèque complète de scripts (hors périmètre mesuré).

## 3. 5.3 DVS — décodeur synthétique fait, réel non validé

- [x] `src/dvs.rs` : générateur/décodeur de timecode synthétique quadratique
  pour `Serato`, `Traktor` et `VirtualDJ` (porteuses 1 000/2 000/1 500 Hz).
- [x] Sortie `DvsPosition` (position, vitesse, pitch, confiance, format) ;
  détection de format sur vitesse nominale ; silence/NaN/entrée impaire → `None`.
- [x] Tests unitaires : position ±1 ms sur les 3 formats, vitesses 0,5/1,0/1,5,
  streaming en blocs, bruit déterministe toléré.
- [x] Absence d'allocation dans `DvsDecoder::process_block` (`tests/no_alloc.rs`,
  test DVS sous feature `controllers`).
- [ ] Protocoles propriétaires réels Serato/Traktor/VirtualDJ : les trames
  réelles, la robustesse en conditions réelles et l'interface carte phono ne
  sont ni implémentées ni validées (documenté comme limite).
- [ ] Validation réelle : entrée phono, face A/B, aiguille, scratch, vitesse
  variable et précision mesurée < 2 ms sur matériel.

## 4. Critères d'acceptation Phase 5

- [x] Contrôleur MIDI virtuel mocké end-to-end (DDJ-400) avec mapping,
  Learn, hot-reload, LED et écrans.
- [x] MIDI Learn persistant vérifié après rechargement disque.
- [x] Lua sandboxé sans `os`/`io`/`package`/`debug`/`dofile`/`loadfile`, quota
  d'instructions et API deck/fx/sampler testés.
- [x] DVS synthétique 3 formats précis à ±1 ms, sans allocation dans le
  décodeur.
- [ ] Contrôleur MIDI/HID physique, écrans et LEDs réels validés.
- [ ] DVS réel Serato/Traktor/VirtualDJ avec carte phono validé.
- [ ] CI verte sur le commit poussé (à vérifier après push).
