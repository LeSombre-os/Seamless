//! Règles des playlists intelligentes : `BPM BETWEEN 120 AND 125 AND key == 8A`.

use crate::library::Track;

/// Opérateur d'une règle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuleOp {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    Between,
    Contains,
}

/// Valeur comparée.
#[derive(Debug, Clone, PartialEq)]
enum RuleValue {
    Number(f64),
    Text(String),
}

/// Champ ciblé par une règle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuleField {
    Bpm,
    Key,
    Energy,
    Artist,
    Title,
    Album,
    Duration,
}

impl RuleField {
    fn parse(name: &str) -> Result<Self, String> {
        match name.to_ascii_lowercase().as_str() {
            "bpm" => Ok(Self::Bpm),
            "key" => Ok(Self::Key),
            "energy" => Ok(Self::Energy),
            "artist" => Ok(Self::Artist),
            "title" => Ok(Self::Title),
            "album" => Ok(Self::Album),
            "duration" => Ok(Self::Duration),
            _ => Err(format!("champ inconnu : {name}")),
        }
    }

    fn is_numeric(self) -> bool {
        matches!(self, Self::Bpm | Self::Energy | Self::Duration)
    }
}

/// Règle atomique.
#[derive(Debug, Clone, PartialEq)]
struct Rule {
    field: RuleField,
    op: RuleOp,
    value: RuleValue,
    second: Option<RuleValue>,
}

impl Rule {
    fn matches(&self, track: &Track) -> bool {
        if self.field.is_numeric() {
            let Some(actual) = numeric_field(track, self.field) else {
                return self.op == RuleOp::Ne;
            };
            let (RuleValue::Number(expected), second) = (&self.value, &self.second) else {
                return false;
            };
            match self.op {
                RuleOp::Eq => (actual - expected).abs() < 1e-9,
                RuleOp::Ne => (actual - expected).abs() >= 1e-9,
                RuleOp::Gt => actual > *expected,
                RuleOp::Ge => actual >= *expected,
                RuleOp::Lt => actual < *expected,
                RuleOp::Le => actual <= *expected,
                RuleOp::Between => match second {
                    Some(RuleValue::Number(high)) => actual >= *expected && actual <= *high,
                    _ => false,
                },
                RuleOp::Contains => false,
            }
        } else {
            let actual = text_field(track, self.field);
            let RuleValue::Text(expected) = &self.value else {
                return false;
            };
            let expected = expected.to_lowercase();
            let Some(actual) = actual else {
                return self.op == RuleOp::Ne;
            };
            let actual = actual.to_lowercase();
            match self.op {
                RuleOp::Eq => actual == expected,
                RuleOp::Ne => actual != expected,
                RuleOp::Contains => actual.contains(&expected),
                RuleOp::Gt => actual > expected,
                RuleOp::Ge => actual >= expected,
                RuleOp::Lt => actual < expected,
                RuleOp::Le => actual <= expected,
                RuleOp::Between => false,
            }
        }
    }
}

fn numeric_field(track: &Track, field: RuleField) -> Option<f64> {
    match field {
        RuleField::Bpm => track.bpm.map(f64::from),
        RuleField::Energy => track.energy.map(f64::from),
        RuleField::Duration => track.duration_seconds,
        _ => None,
    }
}

fn text_field(track: &Track, field: RuleField) -> Option<&str> {
    match field {
        RuleField::Key => track.musical_key.as_deref(),
        RuleField::Artist => Some(&track.artist),
        RuleField::Title => Some(&track.title),
        RuleField::Album => Some(&track.album),
        _ => None,
    }
}

/// Règles combinées (ET au sein d'un groupe, OU entre groupes).
#[derive(Debug, Clone, PartialEq)]
pub struct SmartRules {
    groups: Vec<Vec<Rule>>,
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Word(String),
    Number(f64),
    Quoted(String),
    Op(char, Option<char>),
}

impl Token {
    fn keyword(&self, expected: &str) -> bool {
        matches!(self, Self::Word(word) if word.eq_ignore_ascii_case(expected))
    }
}

impl SmartRules {
    /// Analyse une expression de règles ; renvoie une erreur explicite si invalide.
    pub fn parse(expression: &str) -> Result<Self, String> {
        let tokens = tokenize(expression)?;
        if tokens.is_empty() {
            return Err("règles vides".into());
        }
        let mut groups: Vec<Vec<Rule>> = vec![Vec::new()];
        let mut position = 0;
        let mut expect_rule = true;
        while position < tokens.len() {
            if !expect_rule {
                if tokens[position].keyword("AND") {
                    expect_rule = true;
                    position += 1;
                    continue;
                }
                if tokens[position].keyword("OR") {
                    groups.push(Vec::new());
                    expect_rule = true;
                    position += 1;
                    continue;
                }
                return Err(format!(
                    "opérateur logique AND/OR attendu à la position {position}"
                ));
            }
            let rule = parse_rule(&tokens, &mut position)?;
            groups
                .last_mut()
                .expect("au moins un groupe existe")
                .push(rule);
            expect_rule = false;
        }
        if expect_rule {
            return Err("règle incomplète".into());
        }
        Ok(Self { groups })
    }

    /// Évalue les règles sur une piste.
    pub fn matches(&self, track: &Track) -> bool {
        self.groups
            .iter()
            .any(|group| group.iter().all(|rule| rule.matches(track)))
    }
}

fn parse_rule(tokens: &[Token], position: &mut usize) -> Result<Rule, String> {
    let Some(Token::Word(field_name)) = tokens.get(*position) else {
        return Err(format!("champ attendu à la position {}", *position));
    };
    let field = RuleField::parse(field_name)?;
    *position += 1;
    let Some(operator) = tokens.get(*position) else {
        return Err(format!("opérateur attendu après {field_name}"));
    };
    if operator.keyword("BETWEEN") {
        if !field.is_numeric() {
            return Err(format!("BETWEEN interdit pour le champ {field_name}"));
        }
        *position += 1;
        let low = parse_number(tokens, position)?;
        let Some(connector) = tokens.get(*position) else {
            return Err("AND attendu dans BETWEEN".into());
        };
        if !connector.keyword("AND") {
            return Err("AND attendu dans BETWEEN".into());
        }
        *position += 1;
        let high = parse_number(tokens, position)?;
        if low > high {
            return Err(format!("bornes BETWEEN inversées : {low} > {high}"));
        }
        return Ok(Rule {
            field,
            op: RuleOp::Between,
            value: RuleValue::Number(low),
            second: Some(RuleValue::Number(high)),
        });
    }
    if operator.keyword("CONTAINS") {
        if field.is_numeric() {
            return Err(format!("CONTAINS interdit pour le champ {field_name}"));
        }
        *position += 1;
        let value = parse_text(tokens, position)?;
        return Ok(Rule {
            field,
            op: RuleOp::Contains,
            value: RuleValue::Text(value),
            second: None,
        });
    }
    let op = match operator {
        Token::Op('=', None) | Token::Op('=', Some('=')) => RuleOp::Eq,
        Token::Op('!', Some('=')) => RuleOp::Ne,
        Token::Op('>', None) => RuleOp::Gt,
        Token::Op('>', Some('=')) => RuleOp::Ge,
        Token::Op('<', None) => RuleOp::Lt,
        Token::Op('<', Some('=')) => RuleOp::Le,
        _ => return Err(format!("opérateur invalide pour {field_name}")),
    };
    *position += 1;
    let value = if field.is_numeric() {
        RuleValue::Number(parse_number(tokens, position)?)
    } else {
        RuleValue::Text(parse_text(tokens, position)?)
    };
    Ok(Rule {
        field,
        op,
        value,
        second: None,
    })
}

fn parse_number(tokens: &[Token], position: &mut usize) -> Result<f64, String> {
    match tokens.get(*position) {
        Some(Token::Number(value)) if value.is_finite() => {
            *position += 1;
            Ok(*value)
        }
        Some(Token::Number(_)) => Err("nombre non fini interdit".into()),
        _ => Err(format!("nombre attendu à la position {}", *position)),
    }
}

fn parse_text(tokens: &[Token], position: &mut usize) -> Result<String, String> {
    match tokens.get(*position) {
        Some(Token::Quoted(value)) => {
            *position += 1;
            Ok(value.clone())
        }
        Some(Token::Word(value)) if !is_connector(value) => {
            *position += 1;
            Ok(value.clone())
        }
        _ => Err(format!("texte attendu à la position {}", *position)),
    }
}

fn is_connector(value: &str) -> bool {
    value.eq_ignore_ascii_case("AND")
        || value.eq_ignore_ascii_case("OR")
        || value.eq_ignore_ascii_case("BETWEEN")
        || value.eq_ignore_ascii_case("CONTAINS")
}

fn tokenize(expression: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = expression.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if ch.is_whitespace() {
            index += 1;
            continue;
        }
        if ch == '"' || ch == '\'' {
            let quote = ch;
            index += 1;
            let mut value = String::new();
            let mut closed = false;
            while index < chars.len() {
                let current = chars[index];
                index += 1;
                if current == '\\' && index < chars.len() {
                    value.push(chars[index]);
                    index += 1;
                } else if current == quote {
                    closed = true;
                    break;
                } else {
                    value.push(current);
                }
            }
            if !closed {
                return Err("chaîne non fermée".into());
            }
            tokens.push(Token::Quoted(value));
            continue;
        }
        if matches!(ch, '=' | '!' | '<' | '>') {
            index += 1;
            let next = chars.get(index).copied();
            if ch == '=' {
                if next == Some('=') {
                    tokens.push(Token::Op('=', Some('=')));
                    index += 1;
                } else {
                    tokens.push(Token::Op('=', None));
                }
            } else if (ch == '!' || ch == '<' || ch == '>') && next == Some('=') {
                tokens.push(Token::Op(ch, Some('=')));
                index += 1;
            } else if ch == '<' || ch == '>' {
                tokens.push(Token::Op(ch, None));
            } else {
                return Err("opérateur '!' seul invalide".into());
            }
            continue;
        }
        let start = index;
        while index < chars.len() {
            let current = chars[index];
            if current.is_whitespace() || matches!(current, '=' | '!' | '<' | '>' | '"' | '\'') {
                break;
            }
            index += 1;
        }
        let word: String = chars[start..index].iter().collect();
        if let Ok(number) = word.parse::<f64>() {
            tokens.push(Token::Number(number));
        } else {
            tokens.push(Token::Word(word));
        }
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(
        bpm: Option<f32>,
        key: Option<&str>,
        energy: Option<u8>,
        artist: &str,
        title: &str,
    ) -> Track {
        Track {
            id: 1,
            path: "track.wav".into(),
            title: title.into(),
            artist: artist.into(),
            album: "Album".into(),
            duration_seconds: Some(180.0),
            bpm,
            musical_key: key.map(str::to_string),
            energy,
            file_hash: None,
            added_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn combines_numeric_key_and_energy_rules() {
        let rules =
            SmartRules::parse("BPM BETWEEN 120 AND 125 AND key == 8A AND energy > 5").unwrap();
        let matching = track(Some(124.2), Some("8A"), Some(8), "Artiste", "Titre");
        let wrong_bpm = track(Some(130.0), Some("8A"), Some(8), "Artiste", "Titre");
        let wrong_key = track(Some(124.2), Some("9A"), Some(8), "Artiste", "Titre");
        let wrong_energy = track(Some(124.2), Some("8A"), Some(5), "Artiste", "Titre");
        assert!(rules.matches(&matching));
        assert!(!rules.matches(&wrong_bpm));
        assert!(!rules.matches(&wrong_key));
        assert!(!rules.matches(&wrong_energy));
    }

    #[test]
    fn supports_contains_comparisons_and_or() {
        let rules = SmartRules::parse(
            "artist CONTAINS \"dépôt\" OR BPM >= 128 AND energy != 7 AND key != 1A",
        )
        .unwrap();
        assert!(rules.matches(&track(Some(90.0), Some("1A"), Some(7), "Le Dépôt", "Titre")));
        assert!(rules.matches(&track(Some(128.0), Some("2A"), Some(6), "Autre", "Titre")));
        assert!(!rules.matches(&track(Some(128.0), Some("1A"), Some(6), "Autre", "Titre")));
    }

    #[test]
    fn rejects_invalid_rules() {
        assert!(SmartRules::parse("").is_err());
        assert!(SmartRules::parse("tempo > 120").is_err());
        assert!(SmartRules::parse("BPM CONTAINS 120").is_err());
        assert!(SmartRules::parse("key BETWEEN 1 AND 2").is_err());
        assert!(SmartRules::parse("BPM BETWEEN 130 AND 120").is_err());
        assert!(SmartRules::parse("BPM >").is_err());
        assert!(SmartRules::parse("BPM > 120 energy > 2").is_err());
        assert!(SmartRules::parse("key == \"8A").is_err());
    }
}
