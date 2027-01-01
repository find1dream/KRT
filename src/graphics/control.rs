//! Control data of a graphics command: `key=value` pairs.

/// More than there are keys.
const MAX_PAIRS: usize = 64;

/// The command cannot be understood and is ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Malformed;

#[derive(Debug)]
pub(super) struct Control<'a> {
    pairs: Vec<(u8, &'a str)>,
}

impl<'a> Control<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, Malformed> {
        let text = std::str::from_utf8(data).map_err(|_| Malformed)?;
        let mut pairs = Vec::new();
        for pair in text.split(',').filter(|_| !text.is_empty()) {
            let (key, value) = pair.split_once('=').ok_or(Malformed)?;
            let [key] = key.as_bytes() else {
                return Err(Malformed);
            };
            if value.is_empty() || pairs.len() == MAX_PAIRS {
                return Err(Malformed);
            }
            pairs.push((*key, value));
        }
        Ok(Self { pairs })
    }

    fn value(&self, key: u8) -> Option<&'a str> {
        let mut pairs = self.pairs.iter().rev();
        pairs
            .find(|(name, _)| *name == key)
            .map(|(_, value)| *value)
    }

    /// All keys with their values, each once.
    pub fn pairs(&self) -> impl Iterator<Item = (u8, &'a str)> + '_ {
        let pairs = self.pairs.iter().enumerate();
        pairs
            .filter(|(index, (key, _))| {
                let later = &self.pairs[index + 1..];
                later.iter().all(|(other, _)| other != key)
            })
            .map(|(_, pair)| *pair)
    }

    /// Value of a key that takes a single character.
    pub fn letter(&self, key: u8) -> Result<Option<u8>, Malformed> {
        match self.value(key).map(str::as_bytes) {
            None => Ok(None),
            Some([letter]) => Ok(Some(*letter)),
            Some(_) => Err(Malformed),
        }
    }

    /// Value of a key that takes a number, zero if it is missing.
    pub fn number(&self, key: u8) -> Result<u32, Malformed> {
        let value = self.value(key).unwrap_or("0");
        value.parse().map_err(|_| Malformed)
    }

    /// Like [`Control::number`], also below zero.
    pub fn signed(&self, key: u8) -> Result<i32, Malformed> {
        let value = self.value(key).unwrap_or("0");
        value.parse().map_err(|_| Malformed)
    }

    /// Whether all keys are among `keys`.
    pub fn only_has(&self, keys: &[u8]) -> bool {
        self.pairs.iter().all(|(key, _)| keys.contains(key))
    }
}
