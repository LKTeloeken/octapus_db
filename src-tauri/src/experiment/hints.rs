//! As dicas da política `hint` (cenário B): quando o assistente pergunta algo
//! ao usuário, a resposta é a dica de conhecimento externo que o benchmark dá
//! para aquela pergunta (a `evidence` do BIRD), no idioma do teste.
//!
//! ```toml
//! version = "2026-11-bird-evidence"
//!
//! [[hint]]
//! id = "bird_717"               # o id da pergunta no conjunto
//! source = "bird:717"           # de onde veio (só documenta)
//! en = "..."                    # a `evidence`: PostgreSQL, Redis e os demais
//! pt = "..."
//! [hint.mongodb]                # o MongoDB tem a dica adaptada aos campos dele
//! from = "mongodb_evidence"     # ou "evidence", quando ela falta
//! en = "..."
//! pt = "..."
//! ```
//!
//! O texto de cada paradigma é opcional: um teste sem dica para o seu
//! paradigma não entra numa rodada com a política `hint` (o `Inputs` confere
//! antes de começar). O arquivo inteiro vai para o manifesto, com o hash.

use std::collections::BTreeMap;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::questions::Lang;

/// O paradigma que tem a dica própria; os outros usam a do nível da dica.
const MONGODB: &str = "mongodb";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: Option<String>,
    #[serde(default)]
    hint: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    /// De onde veio (`bird:717`): só documenta o arquivo
    #[allow(dead_code)]
    source: Option<String>,
    en: Option<String>,
    pt: Option<String>,
    mongodb: Option<Mongo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Mongo {
    from: Origin,
    en: String,
    pt: String,
}

/// De onde veio o texto da dica do MongoDB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// A dica do AptMQL-Bench, adaptada aos campos do MongoDB
    MongodbEvidence,
    /// A do BIRD, quando o AptMQL não tem uma
    Evidence,
}

/// O texto de uma dica nos dois idiomas.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Texts {
    en: String,
    pt: String,
}

impl Texts {
    fn get(&self, language: Lang) -> &str {
        match language {
            Lang::Pt => &self.pt,
            Lang::En => &self.en,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Hint {
    general: Option<Texts>,
    mongodb: Option<(Origin, Texts)>,
}

/// O arquivo de dicas, lido e conferido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hints {
    pub version: Option<String>,
    pub sha256: String,
    /// O arquivo como foi lido (vai para o manifesto, para a retomada)
    pub source: String,
    by_question: BTreeMap<String, Hint>,
}

/// Lê e confere o arquivo de dicas.
pub fn load(source: &str) -> Result<Hints, String> {
    let file: File = toml::from_str(source).map_err(|error| format!("dicas: {}", error.message()))?;
    let mut by_question = BTreeMap::new();
    for entry in file.hint {
        let id = entry.id.trim().to_string();
        let filled = |text: &str| !text.trim().is_empty();
        let general = match (entry.en, entry.pt) {
            (Some(en), Some(pt)) if filled(&en) && filled(&pt) => Some(Texts { en, pt }),
            (None, None) => None,
            _ => return Err(format!("dicas: `{id}` precisa de `en` e `pt`, os dois preenchidos")),
        };
        let mongodb = match entry.mongodb {
            Some(Mongo { from, en, pt }) if filled(&en) && filled(&pt) => Some((from, Texts { en, pt })),
            Some(_) => return Err(format!("dicas: `{id}` [hint.mongodb] precisa de `en` e `pt` preenchidos")),
            None => None,
        };
        if id.is_empty() || (general.is_none() && mongodb.is_none()) {
            return Err(format!("dicas: a dica `{id}` não tem id ou não tem texto"));
        }
        if by_question.insert(id.clone(), Hint { general, mongodb }).is_some() {
            return Err(format!("dicas: `{id}` repetida"));
        }
    }
    Ok(Hints {
        version: file.version,
        sha256: hex::encode(Sha256::digest(source.as_bytes())),
        source: source.to_string(),
        by_question,
    })
}

impl Hints {
    /// A dica de uma pergunta no paradigma e no idioma do teste.
    pub fn text(&self, question_id: &str, paradigm: &str, language: Lang) -> Option<&str> {
        let hint = self.by_question.get(question_id)?;
        let texts = match paradigm {
            MONGODB => hint.mongodb.as_ref().map(|(_, texts)| texts),
            _ => hint.general.as_ref(),
        }?;
        Some(texts.get(language))
    }

    /// Quantas dicas do MongoDB vieram de cada origem.
    pub fn mongodb_origins(&self) -> BTreeMap<&'static str, usize> {
        let mut count = BTreeMap::new();
        for (origin, _) in self.by_question.values().filter_map(|hint| hint.mongodb.as_ref()) {
            let name = match origin {
                Origin::MongodbEvidence => "mongodb_evidence",
                Origin::Evidence => "evidence",
            };
            *count.entry(name).or_default() += 1;
        }
        count
    }

    pub fn len(&self) -> usize {
        self.by_question.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"
version = "teste"

[[hint]]
id = "bird_1"
source = "bird:1"
en = "Female refers to gender = 'F'"
pt = "Feminino corresponde a gender = 'F'"
[hint.mongodb]
from = "mongodb_evidence"
en = "Female refers to clients.gender = 'F'"
pt = "Feminino corresponde a clients.gender = 'F'"

[[hint]]
id = "bird_2"
en = "TR000 is the molecule id"
pt = "TR000 é o id da molécula"

[[hint]]
id = "bird_3"
[hint.mongodb]
from = "evidence"
en = "x"
pt = "y"
"#;

    #[test]
    fn picks_the_text_by_paradigm_and_language() {
        let hints = load(SOURCE).unwrap();
        assert_eq!((hints.version.as_deref(), hints.len(), hints.sha256.len()), (Some("teste"), 3, 64));
        assert_eq!(hints.text("bird_1", "postgres", Lang::En), Some("Female refers to gender = 'F'"));
        // O Redis tem as colunas do PostgreSQL: usa a mesma dica
        assert_eq!(hints.text("bird_1", "redis", Lang::Pt), Some("Feminino corresponde a gender = 'F'"));
        assert_eq!(hints.text("bird_1", "mongodb", Lang::Pt), Some("Feminino corresponde a clients.gender = 'F'"));
        // Sem o texto do paradigma, sem dica
        assert_eq!(hints.text("bird_2", "mongodb", Lang::En), None);
        assert_eq!(hints.text("bird_3", "postgres", Lang::En), None);
        assert_eq!(hints.text("bird_9", "postgres", Lang::En), None);
        assert_eq!(hints.mongodb_origins(), BTreeMap::from([("evidence", 1), ("mongodb_evidence", 1)]));
    }

    #[test]
    fn rejects_incomplete_or_repeated_hints() {
        let check = |from: &str, to: &str| load(&SOURCE.replacen(from, to, 1)).unwrap_err();
        assert!(check("pt = \"TR000 é o id da molécula\"\n", "").contains("`bird_2` precisa de `en` e `pt`"));
        assert!(check("pt = \"y\"", "pt = \"  \"").contains("bird_3"));
        assert!(check("id = \"bird_2\"", "id = \"bird_1\"").contains("repetida"));
        assert!(check("from = \"evidence\"", "from = \"chute\"").starts_with("dicas:"));
        assert!(check("id = \"bird_3\"", "id = \"bird_3\"\nautor = \"x\"").starts_with("dicas:"));
    }
}
