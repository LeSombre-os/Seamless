"""Tests headless de app/library.py — tmp_path uniquement, jamais de vrai fichier audio."""
import json, os, sys, time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from app import library
from app.library import GENERAL

KEYS = {"version", "folders", "tracks", "orphans", "updated_at"}


def lib_file(tmp_path):
    return Path(tmp_path) / "data" / "library.json"


def write_lib(tmp_path, payload):
    p = lib_file(tmp_path)
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(json.dumps(payload) if not isinstance(payload, str) else payload)


# ---------- défaut / backward ------------------------------------------------

def test_default_and_backward(tmp_path):
    lib = library.load(str(tmp_path / "data"))            # aucun fichier
    assert set(lib) == KEYS and lib["version"] == 1
    assert lib["folders"] == [{"id": GENERAL, "name": "Général", "autofill": True}]
    assert lib["tracks"] == {} and lib["orphans"] == {}
    # tout path inconnu est en general, sans création d'entrée
    assert library.folder_of(lib, "/m/a.mp3") == GENERAL
    assert library.meta(lib, "/m/a.mp3") == {"folder": GENERAL, "autofill": None}
    assert lib["tracks"] == {}

    # fichier partiel : dossier inconnu -> general, valeurs conservées, general ajouté
    write_lib(tmp_path, {"tracks": {"/m/a.mp3": {"folder": "ghost", "autofill": True},
                                    "/m/b.mp3": {"folder": "general", "size": 12,
                                                 "mtime": 34.5}},
                         "folders": [{"id": "f_1", "name": "Jazz", "autofill": False}]})
    lib = library.load(str(tmp_path / "data"))
    assert lib["folders"][0]["id"] == GENERAL               # general forcé en tête
    assert [f["id"] for f in lib["folders"]] == [GENERAL, "f_1"]
    assert library.folder_of(lib, "/m/a.mp3") == GENERAL
    assert library.meta(lib, "/m/a.mp3")["autofill"] is True
    assert lib["tracks"]["/m/b.mp3"]["size"] == 12
    assert lib["tracks"]["/m/b.mp3"]["mtime"] == 34.5

    # corrompu / pas un objet -> défauts, aucune exception
    write_lib(tmp_path, "garbage")
    assert library.load(str(tmp_path / "data")) == library.new()
    write_lib(tmp_path, "[1, 2]")
    assert library.load(str(tmp_path / "data")) == library.new()


# ---------- dossiers : CRUD, validation --------------------------------------

def test_folders_crud_and_validation(tmp_path):
    lib = library.new()
    f = library.create_folder(lib, "  Techno  ")
    assert isinstance(f, dict) and f["name"] == "Techno"
    assert f["id"].startswith("f_") and len(f["id"]) == 10
    assert f["autofill"] is True                           # inclus par défaut
    assert library.create_folder(lib, "/m") != f           # id unique

    assert isinstance(library.create_folder(lib, ""), str)
    assert isinstance(library.create_folder(lib, "   "), str)
    assert isinstance(library.create_folder(lib, "x" * 41), str)
    assert isinstance(library.create_folder(lib, 42), str)
    assert isinstance(library.create_folder(lib, "techno"), str)   # doublon casse-insensible

    assert library.rename_folder(lib, f["id"], "Hard Techno") is True
    assert library.folders(lib)[1]["name"] == "Hard Techno"
    assert isinstance(library.rename_folder(lib, "f_absent", "X"), str)
    assert isinstance(library.rename_folder(lib, f["id"], "GÉNÉRAL"), str)  # doublon général
    assert isinstance(library.rename_folder(lib, f["id"], ""), str)
    assert library.rename_folder(lib, GENERAL, "Bibliothèque") is True     # renommable
    assert library.folders(lib)[0] == {"id": GENERAL, "name": "Bibliothèque",
                                       "autofill": True}

    # max 40 dossiers (general inclus)
    while len(library.folders(lib)) < library.MAX_FOLDERS:
        assert isinstance(library.create_folder(lib, f"D{len(library.folders(lib))}"), dict)
    assert len(library.folders(lib)) == 40
    assert isinstance(library.create_folder(lib, "trop"), str)


def test_general_indestructible_and_delete_reassigns(tmp_path):
    lib = library.new()
    f = library.create_folder(lib, "Jazz")
    assert isinstance(library.delete_folder(lib, GENERAL), str)   # refus explicite
    assert library.folders(lib)[0]["id"] == GENERAL
    assert isinstance(library.delete_folder(lib, "f_absent"), str)

    assert library.assign(lib, ["/m/a.mp3", "/m/b.mp3"], f["id"]) == 2
    assert library.set_track_autofill(lib, ["/m/a.mp3"], False) == 1
    lib["orphans"]["/m/c.mp3"] = {"folder": f["id"], "autofill": None,
                                  "size": 1, "mtime": 2.0, "seen_at": 3.0}
    assert library.delete_folder(lib, f["id"]) is True
    assert len(library.folders(lib)) == 1
    assert library.folder_of(lib, "/m/a.mp3") == GENERAL
    assert library.folder_of(lib, "/m/b.mp3") == GENERAL
    assert lib["orphans"]["/m/c.mp3"]["folder"] == GENERAL
    assert library.meta(lib, "/m/a.mp3")["autofill"] is False     # override conservé


# ---------- assign / overrides ----------------------------------------------

def test_assign_and_autofill_overrides(tmp_path):
    lib = library.new()
    f = library.create_folder(lib, "House")
    assert library.assign(lib, ["/m/a.mp3", "/m/b.mp3"], f["id"]) == 2
    assert library.assign(lib, ["/m/a.mp3"], f["id"]) == 0         # rien ne change
    assert library.assign(lib, ["/m/c.mp3"], "f_absent") == 0      # dossier inconnu
    assert "/m/c.mp3" not in lib["tracks"]
    assert library.assign(lib, [], f["id"]) == 0
    assert library.assign(lib, [None, 12, ""], f["id"]) == 0

    assert library.set_track_autofill(lib, ["/m/a.mp3"], False) == 1
    assert library.set_track_autofill(lib, ["/m/a.mp3"], False) == 0
    assert library.set_track_autofill(lib, ["/m/b.mp3"], None) == 0  # déjà None (défaut)
    assert library.set_track_autofill(lib, ["/m/c.mp3"], True) == 1  # crée l'entrée
    assert library.set_track_autofill(lib, ["/m/a.mp3"], "yes") == 0
    assert library.meta(lib, "/m/a.mp3") == {"folder": f["id"], "autofill": False}
    assert library.meta(lib, "/m/c.mp3") == {"folder": GENERAL, "autofill": True}

    assert library.set_folder_autofill(lib, f["id"], False) is True
    assert library.folders(lib)[1]["autofill"] is False
    assert library.set_folder_autofill(lib, f["id"], "yes") is False
    assert library.set_folder_autofill(lib, "f_absent", True) is False
    assert library.set_folder_autofill(lib, GENERAL, False) is True


# ---------- reconcile --------------------------------------------------------

def test_reconcile_add_update_and_restore(tmp_path):
    lib = library.new()
    f = library.create_folder(lib, "Techno")
    library.assign(lib, ["/m/a.mp3"], f["id"])
    library.set_track_autofill(lib, ["/m/a.mp3"], False)

    st = library.reconcile(lib, [{"path": "/m/a.mp3", "size": 10, "mtime": 100.0}],
                           full=True)
    assert st["added"] == 0 and st["missing"] == 0 and st["total"] == 1
    assert lib["tracks"]["/m/a.mp3"]["size"] == 10

    # renommage dans le MÊME scan : disparu -> orphelin puis réattribué par (size,mtime)
    st = library.reconcile(lib, [{"path": "/m/b.mp3", "size": 10, "mtime": 100.0}],
                           full=True)
    assert st["restored"] == 1 and st["missing"] == 1 and st["added"] == 0
    assert library.folder_of(lib, "/m/b.mp3") == f["id"]      # dossier conservé
    assert library.meta(lib, "/m/b.mp3")["autofill"] is False
    assert "/m/a.mp3" not in lib["tracks"] and "/m/a.mp3" in lib["orphans"]

    # nouveau path sans signature : general, sans toucher l'orphelin
    st = library.reconcile(lib, [{"path": "/m/b.mp3", "size": 10, "mtime": 100.0},
                                 {"path": "/m/new.mp3", "size": 99, "mtime": 999.0}],
                           full=True)
    assert st["added"] == 1
    assert library.folder_of(lib, "/m/new.mp3") == GENERAL
    assert "/m/a.mp3" in lib["orphans"]


def test_reconcile_ambiguous_and_partial(tmp_path):
    lib = library.new()
    f = library.create_folder(lib, "Amb")
    library.assign(lib, ["/m/a.mp3", "/m/b.mp3"], f["id"])
    library.reconcile(lib, [{"path": "/m/a.mp3", "size": 5, "mtime": 50.0},
                            {"path": "/m/b.mp3", "size": 5, "mtime": 50.0}], full=True)
    st = library.reconcile(lib, [], full=True)                # les deux disparaissent
    assert st["missing"] == 2 and len(lib["orphans"]) == 2
    # deux orphelins de même signature : ambigu -> general, aucun orphelin consommé
    st = library.reconcile(lib, [{"path": "/m/c.mp3", "size": 5, "mtime": 50.0}], full=True)
    assert st["added"] == 1 and st["restored"] == 0
    assert library.folder_of(lib, "/m/c.mp3") == GENERAL
    assert set(lib["orphans"]) == {"/m/a.mp3", "/m/b.mp3"}

    # full=False : ajoute seulement, ne crée ni ne purge d'orphelin
    lib2 = library.new()
    library.reconcile(lib2, [{"path": "/m/x.mp3", "size": 1, "mtime": 1.0}], full=True)
    lib2["orphans"]["/m/old.mp3"] = {"folder": GENERAL, "autofill": None,
                                     "size": 0, "mtime": 0.0,
                                     "seen_at": time.time() - 90 * 86400}
    st = library.reconcile(lib2, [{"path": "/m/y.mp3", "size": 2, "mtime": 2.0}],
                           full=False)
    assert st["added"] == 1 and st["missing"] == 0 and st["pruned"] == 0
    assert "/m/x.mp3" in lib2["tracks"]                       # pas orphelinisé
    assert "/m/old.mp3" in lib2["orphans"]                    # pas purgé


def test_orphans_ttl_and_cap(tmp_path):
    lib = library.new()
    now = time.time()
    lib["orphans"]["/m/old.mp3"] = {"folder": GENERAL, "autofill": None,
                                    "size": 0, "mtime": 0.0, "seen_at": now - 40 * 86400}
    lib["orphans"]["/m/fresh.mp3"] = {"folder": GENERAL, "autofill": None,
                                      "size": 0, "mtime": 0.0, "seen_at": now - 86400}
    assert library.prune_orphans(lib, 30) == 1
    assert set(lib["orphans"]) == {"/m/fresh.mp3"}

    for i in range(library.ORPHAN_CAP + 20):
        lib["orphans"][f"/m/o{i}.mp3"] = {"folder": GENERAL, "autofill": None,
                                          "size": 0, "mtime": 0.0, "seen_at": now - i}
    removed = library.prune_orphans(lib, 30)
    assert removed == 21                                      # 1 fresh + 20 du cap
    assert len(lib["orphans"]) == library.ORPHAN_CAP
    assert "/m/fresh.mp3" not in lib["orphans"]               # le plus ancien est parti

    # full=True prune aussi via reconcile
    lib["orphans"]["/m/expired.mp3"] = {"folder": GENERAL, "autofill": None,
                                        "size": 0, "mtime": 0.0,
                                        "seen_at": now - 60 * 86400}
    st = library.reconcile(lib, [], full=True)
    assert st["pruned"] == 1 and "/m/expired.mp3" not in lib["orphans"]


# ---------- persistance ------------------------------------------------------

def test_save_load_roundtrip(tmp_path):
    d = str(tmp_path / "data")
    lib = library.new()
    f = library.create_folder(lib, "Jazz")
    assert isinstance(f, dict)
    library.assign(lib, ["/m/x.mp3"], f["id"])
    library.set_track_autofill(lib, ["/m/x.mp3"], True)
    library.save(lib, d)
    assert not list((tmp_path / "data").glob("*.tmp"))        # aucun tmp orphelin
    out = library.load(d)
    assert out["folders"] == library.folders(lib)             # ordre + ids stables
    assert out["version"] == 1
    assert library.meta(out, "/m/x.mp3") == {"folder": f["id"], "autofill": True}
    assert isinstance(out["updated_at"], str)
    # save ne mute pas l'appelant (updated_at reste à None)
    assert lib["updated_at"] is None


def test_save_atomic_skip_and_never_raises(tmp_path, monkeypatch):
    d = str(tmp_path / "data")
    lib = library.new()
    library.save(lib, d)
    n = {"c": 0}
    real = os.replace
    monkeypatch.setattr(library.os, "replace",
                        lambda *a, **k: (n.__setitem__("c", n["c"] + 1), real(*a, **k)))
    library.save(lib, d)                                      # identique -> skip
    assert n["c"] == 0
    lib["updated_at"] = "ignoré"                              # updated_at n'entre pas dans la comparaison
    library.save(lib, d)
    assert n["c"] == 0
    library.assign(lib, ["/m/a.mp3"], GENERAL)                # contenu changé -> écrit
    library.save(lib, d)
    assert n["c"] == 1
    monkeypatch.undo()
    assert library.load(d)["tracks"]["/m/a.mp3"]["folder"] == GENERAL

    blocker = tmp_path / "pas-un-dossier"
    blocker.write_text("x")
    library.save(lib, str(blocker))                           # I/O impossible -> silencieux
    assert blocker.read_text() == "x"
