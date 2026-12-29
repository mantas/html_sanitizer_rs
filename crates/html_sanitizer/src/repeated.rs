//! Which repeated attributes of a start tag Nokogiri's HTML5 parser keeps.

/// The number of attributes from which on the parser can keep a repeated one.
pub const LOOKUP_MIN_SIZE: usize = 16;

const ITEM_SIZE: usize = 8;
const BUCKET_SIZE: usize = 16;
const INITIAL_BUCKETS: usize = LOOKUP_MIN_SIZE * 2;
const LOAD_FACTOR_PERCENT: f64 = 60.0;
const HASH_SEED: u64 = 0x00f0_0ba2;
const HASH_BITS: u32 = 48;

/// Every attribute whose outcome is unknown doubles the tables to follow.
const MAX_TABLES: usize = 64;

/// For the attribute names of a start tag in source order, whether the parser keeps the
/// attribute. `None` if that cannot be told.
pub fn kept(names: &[&[u8]]) -> Option<Vec<bool>> {
    let mut known: Vec<&[u8]> = Vec::new();
    let mut tables: Vec<Table> = Vec::new();
    let mut result = Vec::with_capacity(names.len());

    for &name in names {
        if known.len() >= LOOKUP_MIN_SIZE && tables.is_empty() {
            tables.push(Table::new(INITIAL_BUCKETS));
            for &earlier in &known {
                tables = insert_into_all(tables, earlier)?;
            }
        }

        let repeated = if tables.is_empty() {
            known.contains(&name)
        } else {
            let found = tables[0].contains(name)?;
            for table in &tables[1..] {
                if table.contains(name)? != found {
                    return None;
                }
            }
            found
        };

        result.push(!repeated);
        if !repeated {
            known.push(name);
            if !tables.is_empty() {
                tables = insert_into_all(tables, name)?;
            }
        }
    }

    Some(result)
}

fn insert_into_all(tables: Vec<Table>, name: &[u8]) -> Option<Vec<Table>> {
    let mut outcomes: Vec<Table> = Vec::new();
    for table in tables {
        let mut inserted = Vec::new();
        table.insert(name, &mut inserted);
        for outcome in inserted {
            if !outcomes.contains(&outcome) {
                outcomes.push(outcome);
            }
        }
    }

    (outcomes.len() <= MAX_TABLES).then_some(outcomes)
}

#[derive(Clone, Copy)]
struct Entry {
    hash: u64,
    /// The distance to the bucket the hash points at, plus one. Zero marks a free bucket.
    distance: u64,
    item: [u8; ITEM_SIZE],
}

impl Entry {
    fn new(name: &[u8]) -> Self {
        let mut item = [0; ITEM_SIZE];
        let length = name.len().min(ITEM_SIZE);
        item[..length].copy_from_slice(&name[..length]);

        Self {
            hash: hash(name),
            distance: 1,
            item,
        }
    }
}

/// The parser's lookup table, byte for byte.
#[derive(Clone, PartialEq, Eq)]
struct Table {
    buckets: Vec<u8>,
    count: usize,
}

enum Compared {
    Equal,
    Different,
    Unknown,
}

impl Table {
    fn new(buckets: usize) -> Self {
        Self {
            buckets: vec![0; buckets * BUCKET_SIZE],
            count: 0,
        }
    }

    fn len(&self) -> usize {
        self.buckets.len() / BUCKET_SIZE
    }

    fn grow_at(&self) -> usize {
        (self.len() as f64 * (LOAD_FACTOR_PERCENT / 100.0)) as usize
    }

    fn home(&self, hash: u64) -> usize {
        hash as usize & (self.len() - 1)
    }

    fn next(&self, index: usize) -> usize {
        (index + 1) & (self.len() - 1)
    }

    fn entry(&self, index: usize) -> Entry {
        let bucket = &self.buckets[index * BUCKET_SIZE..(index + 1) * BUCKET_SIZE];
        let header = u64::from_le_bytes(bucket[..8].try_into().unwrap());

        Entry {
            hash: header & ((1 << HASH_BITS) - 1),
            distance: header >> HASH_BITS,
            item: bucket[8..].try_into().unwrap(),
        }
    }

    fn write(&mut self, index: usize, entry: Entry) {
        let bucket = &mut self.buckets[index * BUCKET_SIZE..(index + 1) * BUCKET_SIZE];
        bucket[..8].copy_from_slice(&(entry.hash | entry.distance << HASH_BITS).to_le_bytes());
        bucket[8..].copy_from_slice(&entry.item);
    }

    fn compare(&self, name: &[u8], index: usize) -> Compared {
        let item = index * BUCKET_SIZE + 8;
        for offset in 0..=name.len() {
            let Some(&stored) = self.buckets.get(item + offset) else {
                return Compared::Unknown;
            };
            if name.get(offset).copied().unwrap_or(0) != stored {
                return Compared::Different;
            }
        }

        Compared::Equal
    }

    fn contains(&self, name: &[u8]) -> Option<bool> {
        let hash = hash(name);
        let mut index = self.home(hash);
        loop {
            let entry = self.entry(index);
            if entry.distance == 0 {
                return Some(false);
            }
            if entry.hash == hash {
                match self.compare(name, index) {
                    Compared::Equal => return Some(true),
                    Compared::Different => {}
                    Compared::Unknown => return None,
                }
            }
            index = self.next(index);
        }
    }

    /// Adds every table the insertion can lead to.
    fn insert(mut self, name: &[u8], outcomes: &mut Vec<Table>) {
        if self.count >= self.grow_at() {
            self.grow();
        }

        let mut entry = Entry::new(name);
        let mut index = self.home(entry.hash);
        loop {
            let stored = self.entry(index);
            if stored.distance == 0 {
                self.write(index, entry);
                self.count += 1;
                outcomes.push(self);
                return;
            }
            if stored.hash == entry.hash {
                let difference = (0..ITEM_SIZE)
                    .find(|&at| entry.item[at] != stored.item[at] || entry.item[at] == 0);
                match difference {
                    // Both end here, and the entry replaces the stored one, which is the same.
                    Some(at) if entry.item[at] == stored.item[at] => {
                        outcomes.push(self);
                        return;
                    }
                    Some(_) => {}
                    // Either outcome is possible.
                    None => outcomes.push(self.clone()),
                }
            }
            if stored.distance < entry.distance {
                self.write(index, entry);
                entry = stored;
            }
            index = self.next(index);
            entry.distance += 1;
        }
    }

    fn grow(&mut self) {
        let mut grown = Table::new(self.len() * 2);
        grown.count = self.count;

        for index in 0..self.len() {
            let mut entry = self.entry(index);
            if entry.distance == 0 {
                continue;
            }
            entry.distance = 1;
            let mut target = grown.home(entry.hash);
            loop {
                let stored = grown.entry(target);
                if stored.distance == 0 {
                    grown.write(target, entry);
                    break;
                }
                if stored.distance < entry.distance {
                    grown.write(target, entry);
                    entry = stored;
                }
                target = grown.next(target);
                entry.distance += 1;
            }
        }

        *self = grown;
    }
}

fn hash(name: &[u8]) -> u64 {
    xxh64(name, HASH_SEED) & ((1 << HASH_BITS) - 1)
}

const PRIME_1: u64 = 11_400_714_785_074_694_791;
const PRIME_2: u64 = 14_029_467_366_897_019_727;
const PRIME_3: u64 = 1_609_587_929_392_839_161;
const PRIME_4: u64 = 9_650_029_242_287_828_579;
const PRIME_5: u64 = 2_870_177_450_012_600_261;

fn xxh64_round(accumulator: u64, input: &[u8]) -> u64 {
    let lane = u64::from_le_bytes(input[..8].try_into().unwrap());

    accumulator
        .wrapping_add(lane.wrapping_mul(PRIME_2))
        .rotate_left(31)
        .wrapping_mul(PRIME_1)
}

fn xxh64_merge(hash: u64, accumulator: u64) -> u64 {
    let mixed = accumulator
        .wrapping_mul(PRIME_2)
        .rotate_left(31)
        .wrapping_mul(PRIME_1);

    (hash ^ mixed).wrapping_mul(PRIME_1).wrapping_add(PRIME_4)
}

fn xxh64(data: &[u8], seed: u64) -> u64 {
    let mut rest = data;
    let mut hash = if data.len() >= 32 {
        let mut v1 = seed.wrapping_add(PRIME_1).wrapping_add(PRIME_2);
        let mut v2 = seed.wrapping_add(PRIME_2);
        let mut v3 = seed;
        let mut v4 = seed.wrapping_sub(PRIME_1);
        while rest.len() >= 32 {
            v1 = xxh64_round(v1, rest);
            v2 = xxh64_round(v2, &rest[8..]);
            v3 = xxh64_round(v3, &rest[16..]);
            v4 = xxh64_round(v4, &rest[24..]);
            rest = &rest[32..];
        }

        let hash = v1
            .rotate_left(1)
            .wrapping_add(v2.rotate_left(7))
            .wrapping_add(v3.rotate_left(12))
            .wrapping_add(v4.rotate_left(18));
        [v1, v2, v3, v4].into_iter().fold(hash, xxh64_merge)
    } else {
        seed.wrapping_add(PRIME_5)
    };

    hash = hash.wrapping_add(data.len() as u64);

    while rest.len() >= 8 {
        let lane = u64::from_le_bytes(rest[..8].try_into().unwrap())
            .wrapping_mul(PRIME_2)
            .rotate_left(31)
            .wrapping_mul(PRIME_1);
        hash = (hash ^ lane)
            .rotate_left(27)
            .wrapping_mul(PRIME_1)
            .wrapping_add(PRIME_4);
        rest = &rest[8..];
    }
    if rest.len() >= 4 {
        let lane = u64::from(u32::from_le_bytes(rest[..4].try_into().unwrap()));
        hash = (hash ^ lane.wrapping_mul(PRIME_1))
            .rotate_left(23)
            .wrapping_mul(PRIME_2)
            .wrapping_add(PRIME_3);
        rest = &rest[4..];
    }
    for &byte in rest {
        hash = (hash ^ u64::from(byte).wrapping_mul(PRIME_5))
            .rotate_left(11)
            .wrapping_mul(PRIME_1);
    }

    hash ^= hash >> 33;
    hash = hash.wrapping_mul(PRIME_2);
    hash ^= hash >> 29;
    hash = hash.wrapping_mul(PRIME_3);
    hash ^ hash >> 32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept_of(names: &[&str]) -> Option<Vec<bool>> {
        kept(&names.iter().map(|name| name.as_bytes()).collect::<Vec<_>>())
    }

    fn many() -> Vec<String> {
        (0..16).map(|i| format!("a{i}")).collect()
    }

    fn with_many<'a>(many: &'a [String], more: &[&'a str]) -> Vec<&'a str> {
        many.iter()
            .map(String::as_str)
            .chain(more.iter().copied())
            .collect()
    }

    #[test]
    fn hashes_like_the_table() {
        // The value the table's own self test checks.
        assert_eq!(xxh64(b"hello", 1), 2_584_346_877_953_614_258);
        // The stripes of 32 bytes, against the reference implementation of XXH64.
        assert_eq!(xxh64(b"", 0), 0xEF46_DB37_51D8_E999);
        assert_eq!(
            xxh64(b"Nobody inspects the spammish repetition", 0),
            0xFBCE_A83C_8A37_8BF1
        );
    }

    #[test]
    fn drops_repeated_names_among_few_attributes() {
        assert_eq!(
            kept_of(&["href", "a-long-name", "href", "a-long-name"]),
            Some(vec![true, true, false, false])
        );
    }

    #[test]
    fn drops_repeated_short_names_among_many_attributes() {
        let many = many();

        assert_eq!(
            kept_of(&with_many(
                &many,
                &["href", "a3", "href", "seven77", "seven77"]
            ))
            .map(|kept| kept[16..].to_vec()),
            Some(vec![true, false, false, true, false])
        );
    }

    #[test]
    fn keeps_a_repeated_long_name_among_many_attributes() {
        let many = many();

        assert_eq!(
            kept_of(&with_many(&many, &["a-long-name", "a-long-name"]))
                .map(|kept| kept[16..].to_vec()),
            Some(vec![true, true])
        );
    }

    #[test]
    fn drops_a_long_name_repeated_before_the_table_is_in_use() {
        let many = many();
        let mut names = vec!["a-long-name", "a-long-name"];
        names.extend(many.iter().map(String::as_str));

        assert_eq!(
            kept_of(&names).map(|kept| kept[..2].to_vec()),
            Some(vec![true, false])
        );
    }
}
