//! Aide à la sélection Camelot/BPM et planification d'Automix (fade, cut, tempo match).

use crate::library::{Library, LibraryError, Track};

/// Découpe une tonalité Camelot (`1A`..`12B`) en numéro et lettre.
fn parse_camelot(key: &str) -> Option<(u8, char)> {
    let normalized = key.trim().to_ascii_uppercase();
    if normalized.len() < 2 {
        return None;
    }
    let (number_part, letter_part) = normalized.split_at(normalized.len() - 1);
    let letter = letter_part.chars().next()?;
    if letter != 'A' && letter != 'B' {
        return None;
    }
    let number: u8 = number_part.parse().ok()?;
    (1..=12).contains(&number).then_some((number, letter))
}

/// Renvoie les tonalités Camelot compatibles (même clé, ±1, +7, +9).
pub fn camelot_neighbors(key: &str) -> Option<Vec<String>> {
    let (number, letter) = parse_camelot(key)?;
    let offsets: [i16; 5] = [0, 1, -1, 7, 9];
    Some(
        offsets
            .into_iter()
            .map(|offset| {
                let wrapped = (i16::from(number) - 1 + offset).rem_euclid(12) + 1;
                format!("{wrapped}{letter}")
            })
            .collect(),
    )
}

/// Indique si deux tonalités Camelot sont compatibles harmoniquement.
pub fn camelot_compatible(first: &str, second: &str) -> bool {
    let Some(neighbors) = camelot_neighbors(first) else {
        return false;
    };
    let normalized = second.trim().to_ascii_uppercase();
    neighbors.iter().any(|neighbor| neighbor == &normalized)
}

/// Proposition de piste pour enchaîner après une piste de référence.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackSuggestion {
    /// Piste candidate.
    pub track: Track,
    /// Score de pertinence (0 à 1).
    pub score: f32,
    /// Écart de BPM en pourcentage par rapport à la référence.
    pub bpm_delta_percent: f32,
    /// Vrai si les deux tonalités sont connues et compatibles Camelot.
    pub key_compatible: bool,
}

/// Mode de transition entre deux morceaux.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionMode {
    /// Fondu enchaîné pendant `fade_seconds`.
    Fade,
    /// Coupe nette sans recouvrement.
    Cut,
    /// Fondu avec ajustement de tempo du morceau entrant.
    TempoMatch,
}

/// Transition planifiée entre deux morceaux.
#[derive(Debug, Clone, PartialEq)]
pub struct AutomixTransition {
    /// Identifiant de la piste sortante.
    pub from_track_id: i64,
    /// Identifiant de la piste entrante.
    pub to_track_id: i64,
    /// Mode de transition.
    pub mode: TransitionMode,
    /// Durée de la transition en secondes (0 pour une coupe).
    pub duration_seconds: f64,
    /// Rapport de vitesse à appliquer au morceau entrant (1 hors tempo match).
    pub tempo_ratio: f32,
}

/// Plan d'automix d'une liste ordonnée de morceaux.
#[derive(Debug, Clone, PartialEq)]
pub struct AutomixPlan {
    /// Morceaux enchaînés dans l'ordre.
    pub tracks: Vec<Track>,
    /// Transitions entre paires consécutives (`tracks.len() - 1`).
    pub transitions: Vec<AutomixTransition>,
}

impl Library {
    /// Suggère des pistes à ±3 % de BPM, en écartant les tonalités connues incompatibles.
    pub fn suggest_tracks(
        &self,
        reference: &Track,
        limit: usize,
    ) -> Result<Vec<TrackSuggestion>, LibraryError> {
        let Some(reference_bpm) = reference.bpm.filter(|bpm| bpm.is_finite() && *bpm > 0.0) else {
            return Ok(Vec::new());
        };
        let mut suggestions = Vec::new();
        for track in self.list_tracks()? {
            if track.id == reference.id || limit == 0 {
                continue;
            }
            let Some(bpm) = track.bpm.filter(|bpm| bpm.is_finite() && *bpm > 0.0) else {
                continue;
            };
            let delta = (bpm - reference_bpm) / reference_bpm;
            let delta_percent = delta.abs() * 100.0;
            if delta_percent > 3.0 + f32::EPSILON {
                continue;
            }
            let key_compatible = match (
                reference.musical_key.as_deref(),
                track.musical_key.as_deref(),
            ) {
                (Some(first), Some(second)) => {
                    if !camelot_compatible(first, second) {
                        continue;
                    }
                    true
                }
                _ => false,
            };
            let closeness = (1.0 - (delta_percent / 3.0).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let score = closeness * 0.6 + if key_compatible { 0.4 } else { 0.0 };
            suggestions.push(TrackSuggestion {
                track,
                score,
                bpm_delta_percent: delta_percent,
                key_compatible,
            });
        }
        suggestions.sort_by(|left, right| {
            right
                .score
                .total_cmp(&left.score)
                .then_with(|| left.track.id.cmp(&right.track.id))
        });
        suggestions.truncate(limit);
        Ok(suggestions)
    }
}

/// Planifie les transitions d'une liste de morceaux selon le mode demandé.
pub fn plan_automix(
    tracks: &[Track],
    mode: TransitionMode,
    fade_seconds: f64,
) -> Result<AutomixPlan, LibraryError> {
    if matches!(mode, TransitionMode::Fade | TransitionMode::TempoMatch)
        && (!fade_seconds.is_finite() || fade_seconds <= 0.0)
    {
        return Err(LibraryError::Format(
            "durée de fondu invalide (doit être finie et > 0)".into(),
        ));
    }
    let mut transitions = Vec::with_capacity(tracks.len().saturating_sub(1));
    for pair in tracks.windows(2) {
        let from = &pair[0];
        let to = &pair[1];
        let (duration_seconds, tempo_ratio) = match mode {
            TransitionMode::Fade => (fade_seconds, 1.0),
            TransitionMode::Cut => (0.0, 1.0),
            TransitionMode::TempoMatch => {
                let from_bpm = from.bpm.filter(|bpm| bpm.is_finite() && *bpm > 0.0);
                let to_bpm = to.bpm.filter(|bpm| bpm.is_finite() && *bpm > 0.0);
                let (Some(from_bpm), Some(to_bpm)) = (from_bpm, to_bpm) else {
                    return Err(LibraryError::Format(format!(
                        "tempo manquant pour la transition {} → {}",
                        from.id, to.id
                    )));
                };
                (fade_seconds, from_bpm / to_bpm)
            }
        };
        transitions.push(AutomixTransition {
            from_track_id: from.id,
            to_track_id: to.id,
            mode,
            duration_seconds,
            tempo_ratio,
        });
    }
    Ok(AutomixPlan {
        tracks: tracks.to_vec(),
        transitions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    fn insert_track(library: &mut Library, path: &str, bpm: Option<f32>, key: Option<&str>) -> i64 {
        library
            .connection
            .execute(
                "INSERT INTO tracks (path, title, artist, album, bpm, musical_key, added_at, updated_at)
                 VALUES (?1, ?2, 'Artiste', 'Album', ?3, ?4, 0, 0)",
                params![path, path, bpm, key],
            )
            .unwrap();
        library.connection.last_insert_rowid()
    }

    fn track(id: i64, bpm: Option<f32>) -> Track {
        Track {
            id,
            path: format!("{id}.wav"),
            title: format!("Titre {id}"),
            artist: "Artiste".into(),
            album: "Album".into(),
            duration_seconds: Some(180.0),
            bpm,
            musical_key: None,
            energy: None,
            file_hash: None,
            added_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn camelot_neighbors_and_compatibility() {
        let neighbors = camelot_neighbors("12A").unwrap();
        assert!(neighbors.contains(&"12A".to_string()));
        assert!(neighbors.contains(&"1A".to_string()));
        assert!(neighbors.contains(&"11A".to_string()));
        assert!(neighbors.contains(&"7A".to_string()));
        assert!(neighbors.contains(&"9A".to_string()));
        assert!(camelot_compatible("8A", "9A"));
        assert!(camelot_compatible("8A", "8a"));
        assert!(!camelot_compatible("8A", "10A"));
        assert!(!camelot_compatible("8A", "8B"));
        assert!(camelot_neighbors("13A").is_none());
        assert!(camelot_neighbors("0B").is_none());
        assert!(camelot_neighbors("8C").is_none());
    }

    #[test]
    fn suggestions_filter_bpm_camelot_and_missing_key() {
        let mut library = Library::open_in_memory().unwrap();
        let reference_id = insert_track(&mut library, "ref.wav", Some(120.0), Some("8A"));
        let compatible_id = insert_track(&mut library, "compatible.wav", Some(122.0), Some("9A"));
        let incompatible_key_id = insert_track(&mut library, "key.wav", Some(119.0), Some("11A"));
        let out_of_range_id = insert_track(&mut library, "fast.wav", Some(124.5), Some("8A"));
        let missing_key_id = insert_track(&mut library, "nokey.wav", Some(121.0), None);
        let reference = library.get_track(reference_id).unwrap().unwrap();
        let suggestions = library.suggest_tracks(&reference, 10).unwrap();
        assert_eq!(suggestions.len(), 2);
        assert_eq!(suggestions[0].track.id, compatible_id);
        assert!(suggestions[0].key_compatible);
        assert_eq!(suggestions[1].track.id, missing_key_id);
        assert!(!suggestions[1].key_compatible);
        assert!(!suggestions
            .iter()
            .any(|item| item.track.id == incompatible_key_id || item.track.id == out_of_range_id));
        assert!(library
            .suggest_tracks(&track(99, None), 10)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn automix_plans_five_tracks_continuously() {
        let tracks: Vec<Track> = (1..=5)
            .map(|id| track(id, Some(120.0 + id as f32)))
            .collect();
        let plan = plan_automix(&tracks, TransitionMode::Fade, 3.0).unwrap();
        assert_eq!(plan.tracks.len(), 5);
        assert_eq!(plan.transitions.len(), 4);
        for (index, transition) in plan.transitions.iter().enumerate() {
            assert_eq!(transition.from_track_id, tracks[index].id);
            assert_eq!(transition.to_track_id, tracks[index + 1].id);
            assert_eq!(transition.mode, TransitionMode::Fade);
            assert_eq!(transition.duration_seconds, 3.0);
            assert_eq!(transition.tempo_ratio, 1.0);
        }
        let cut = plan_automix(&tracks, TransitionMode::Cut, 0.0).unwrap();
        assert!(cut
            .transitions
            .iter()
            .all(|item| item.duration_seconds == 0.0));
    }

    #[test]
    fn tempo_match_ratio_and_missing_bpm() {
        let tracks = vec![track(1, Some(128.0)), track(2, Some(160.0))];
        let plan = plan_automix(&tracks, TransitionMode::TempoMatch, 2.5).unwrap();
        assert!((plan.transitions[0].tempo_ratio - 0.8).abs() < 1e-6);
        assert_eq!(plan.transitions[0].duration_seconds, 2.5);
        assert!(plan_automix(&tracks, TransitionMode::Fade, 0.0).is_err());
        assert!(plan_automix(
            &[track(1, None), track(2, Some(120.0))],
            TransitionMode::TempoMatch,
            2.0
        )
        .is_err());
    }
}
