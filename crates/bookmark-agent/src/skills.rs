//! Skills are Markdown files with a name and a description.
//!
//! The model always sees the descriptions and loads the full text only when it
//! needs it. Built-in skills are compiled in from `skills/`; users add their own,
//! or replace a built-in one by reusing its name, in a folder of the same shape:
//! `<folder>/<name>/SKILL.md`.

use std::{fs, path::Path};

use bookmark_core::{Error, Result};
use include_dir::{Dir, include_dir};
use serde::{Deserialize, Serialize};

static BUILT_IN: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/skills");
const FILE_NAME: &str = "SKILL.md";

#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub instructions: String,
    pub built_in: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
    pub built_in: bool,
}

#[derive(Deserialize)]
struct FrontMatter {
    name: String,
    description: String,
}

impl Skill {
    pub fn parse(source: &str, built_in: bool) -> Result<Self> {
        let invalid = |reason: &str| Error::Invalid(format!("skill: {reason}"));
        let source = source.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        let (front, instructions) = source
            .strip_prefix("---\n")
            .and_then(|rest| rest.split_once("\n---\n"))
            .ok_or_else(|| invalid("missing front matter"))?;
        let front: FrontMatter =
            serde_yaml_ng::from_str(front).map_err(|error| invalid(&error.to_string()))?;
        if front.name.trim().is_empty() || instructions.trim().is_empty() {
            return Err(invalid("the name and the instructions are required"));
        }
        Ok(Self {
            name: front.name.trim().to_owned(),
            description: front.description.trim().to_owned(),
            instructions: instructions.trim().to_owned(),
            built_in,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct SkillRegistry {
    skills: Vec<Skill>,
    unreadable: Vec<String>,
}

impl SkillRegistry {
    /// Loads the built-in skills, then the user's. Invalid ones are listed in
    /// [`unreadable`](Self::unreadable).
    pub fn load(user_dir: Option<&Path>) -> Self {
        let mut registry = Self::default();
        for dir in BUILT_IN.dirs() {
            let file = dir.get_file(dir.path().join(FILE_NAME));
            if let Some(source) = file.and_then(|f| f.contents_utf8()) {
                registry.add_source(source, true, &dir.path().to_string_lossy());
            }
        }
        let folders = user_dir.and_then(|dir| fs::read_dir(dir).ok());
        for entry in folders.into_iter().flatten().flatten() {
            if let Ok(source) = fs::read_to_string(entry.path().join(FILE_NAME)) {
                registry.add_source(&source, false, &entry.file_name().to_string_lossy());
            }
        }
        registry.skills.sort_by(|a, b| a.name.cmp(&b.name));
        registry
    }

    fn add_source(&mut self, source: &str, built_in: bool, folder: &str) {
        match Skill::parse(source, built_in) {
            Ok(skill) => {
                self.skills.retain(|s| s.name != skill.name);
                self.skills.push(skill);
            }
            Err(error) => {
                tracing::warn!(folder, %error, "skipping invalid skill");
                self.unreadable.push(folder.to_owned());
            }
        }
    }

    pub fn without(mut self, disabled: &[String]) -> Self {
        self.skills.retain(|skill| !disabled.contains(&skill.name));
        self
    }

    /// Folders of skills that could not be used. The log says why.
    pub fn unreadable(&self) -> &[String] {
        &self.unreadable
    }

    pub fn iter(&self) -> impl Iterator<Item = &Skill> {
        self.skills.iter()
    }

    pub fn get(&self, name: &str) -> Option<&Skill> {
        self.skills.iter().find(|skill| skill.name == name.trim())
    }

    pub fn infos(&self) -> Vec<SkillInfo> {
        self.iter()
            .map(|skill| SkillInfo {
                name: skill.name.clone(),
                description: skill.description.clone(),
                built_in: skill.built_in,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_skill_is_valid() {
        let registry = SkillRegistry::load(None);
        assert_eq!(registry.iter().count(), BUILT_IN.dirs().count());
        for skill in registry.iter() {
            assert!(!skill.description.is_empty(), "{} has no description", skill.name);
            assert!(BUILT_IN.get_dir(&skill.name).is_some(), "{} is misfiled", skill.name);
        }
    }

    /// Small models follow what they read to the letter: a wrong name costs them a step.
    #[test]
    fn built_in_skills_only_name_what_exists() {
        let registry = SkillRegistry::load(None);
        let specs: Vec<_> = crate::tools::all().iter().map(|tool| tool.spec()).collect();
        let known: std::collections::HashSet<String> = registry
            .iter()
            .map(|skill| skill.name.clone())
            .chain(specs.iter().map(|spec| spec.name.to_owned()))
            .chain([crate::review::REPORT_REMARKS.to_owned()])
            .collect();
        for skill in registry.iter() {
            for (index, name) in skill.instructions.split('`').enumerate() {
                let is_name = index % 2 == 1
                    && (name.contains('_') || name.contains('-'))
                    && name.chars().all(|c| c.is_ascii_lowercase() || matches!(c, '_' | '-'));
                let is_argument =
                    specs.iter().any(|spec| spec.parameters["properties"].get(name).is_some());
                assert!(
                    !is_name || is_argument || known.contains(name),
                    "{} mentions {name}",
                    skill.name
                );
            }
            assert!(skill.instructions.split_whitespace().count() < 1000, "{}", skill.name);
        }
    }

    #[test]
    fn user_skills_extend_and_replace() {
        let dir = tempfile::tempdir().unwrap();
        for (folder, source) in [
            ("noir", "---\nname: noir\ndescription: Hard-boiled.\n---\nBe terse."),
            ("mine", "---\r\nname: illustrate\r\ndescription: Mine.\r\n---\r\nInk only."),
            ("broken", "no front matter"),
        ] {
            fs::create_dir(dir.path().join(folder)).unwrap();
            fs::write(dir.path().join(folder).join(FILE_NAME), source).unwrap();
        }
        let registry = SkillRegistry::load(Some(dir.path()));
        assert_eq!(registry.get("noir").unwrap().instructions, "Be terse.");
        assert_eq!(registry.get("illustrate").unwrap().instructions, "Ink only.");
        assert_eq!(registry.iter().count(), BUILT_IN.dirs().count() + 1);
        assert_eq!(registry.unreadable(), ["broken"]);
        assert!(registry.without(&["noir".into()]).get("noir").is_none());
    }
}
