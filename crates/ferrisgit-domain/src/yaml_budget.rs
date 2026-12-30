//! What a YAML text holds once its aliases are replaced with what they name. A few lines of aliases that name one another
//! can stand for billions of values, so they are counted, without keeping any, before the text is read for good.

use std::cell::Cell;
use std::fmt;

use serde::de::{
    DeserializeSeed, Deserializer, EnumAccess, Error, MapAccess, SeqAccess, VariantAccess, Visitor,
};

/// Values, lists, maps and keys: well over what 500 jobs hold.
const MAX_NODES: usize = 100_000;
const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;

/// An error when the text isn't YAML, or holds too much.
pub(crate) fn check(yaml: &str) -> Result<(), serde_yaml_ng::Error> {
    let budget = Budget {
        nodes: Cell::new(MAX_NODES),
        text: Cell::new(MAX_TEXT_BYTES),
    };
    (&budget).deserialize(serde_yaml_ng::Deserializer::from_str(yaml))
}

struct Budget {
    nodes: Cell<usize>,
    text: Cell<usize>,
}

impl Budget {
    fn take<E: Error>(&self, text: usize) -> Result<(), E> {
        match (
            self.nodes.get().checked_sub(1),
            self.text.get().checked_sub(text),
        ) {
            (Some(nodes), Some(text)) => {
                self.nodes.set(nodes);
                self.text.set(text);
                Ok(())
            }
            _ => Err(E::custom("the file holds too much, its aliases included")),
        }
    }
}

impl<'de> DeserializeSeed<'de> for &Budget {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for &Budget {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a YAML value")
    }

    fn visit_bool<E: Error>(self, _: bool) -> Result<(), E> {
        self.take(0)
    }

    fn visit_i64<E: Error>(self, _: i64) -> Result<(), E> {
        self.take(0)
    }

    fn visit_u64<E: Error>(self, _: u64) -> Result<(), E> {
        self.take(0)
    }

    fn visit_i128<E: Error>(self, _: i128) -> Result<(), E> {
        self.take(0)
    }

    fn visit_u128<E: Error>(self, _: u128) -> Result<(), E> {
        self.take(0)
    }

    fn visit_f64<E: Error>(self, _: f64) -> Result<(), E> {
        self.take(0)
    }

    fn visit_str<E: Error>(self, text: &str) -> Result<(), E> {
        self.take(text.len())
    }

    fn visit_unit<E: Error>(self) -> Result<(), E> {
        self.take(0)
    }

    fn visit_none<E: Error>(self) -> Result<(), E> {
        self.take(0)
    }

    fn visit_some<D: Deserializer<'de>>(self, value: D) -> Result<(), D::Error> {
        self.deserialize(value)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<(), A::Error> {
        self.take(0)?;
        while items.next_element_seed(self)?.is_some() {}
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<(), A::Error> {
        self.take(0)?;
        while entries.next_key_seed(self)?.is_some() {
            entries.next_value_seed(self)?;
        }
        Ok(())
    }

    /// A value with a tag, `!name`.
    fn visit_enum<A: EnumAccess<'de>>(self, tagged: A) -> Result<(), A::Error> {
        let ((), value) = tagged.variant_seed(self)?;
        value.newtype_variant_seed(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_of_every_kind_are_accepted() {
        for yaml in [
            "",
            "a: 1\nb: [true, ~, 1.5, -3, text]\nc: !tagged {d: e}",
            "base: &base {image: alpine}\njobs: [*base, *base]",
            "text: |\n  several\n  lines\n",
        ] {
            check(yaml).unwrap_or_else(|e| panic!("{yaml}: {e}"));
        }
    }

    #[test]
    fn what_aliases_stand_for_is_counted() {
        // Six levels of ten: a million values in a few hundred bytes.
        let mut yaml = "l0: &l0 [a, a, a, a, a, a, a, a, a, a]\n".to_string();
        for level in 1..6 {
            let before = vec![format!("*l{}", level - 1); 10].join(", ");
            yaml.push_str(&format!("l{level}: &l{level} [{before}]\n"));
        }
        assert!(check(&yaml).is_err());

        let long = format!(
            "text: &text {}\nlist: [{}]",
            "a".repeat(100_000),
            vec!["*text"; 100].join(", ")
        );
        let refused = check(&long).unwrap_err().to_string();
        assert!(refused.contains("holds too much"), "{refused}");
    }
}
