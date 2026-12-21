# Tags are a year or a name, and nothing else

Tags used to come in three kinds: year, genre and custom. Genre and custom are both sets of free-form names with no structural difference, so keeping them apart only made `genre:Pop` from the file and `custom:Pop` from the user two separate filter conditions with the same label. We merge them into one kind. The year stays separate because a track has exactly one, with an automatic, fixed or fixed-unset state and embedded candidates to resolve; no other tag has that shape. We will not add further kinds (mood, BPM band, label and so on) in the future: a new grouping is expressed as names, not as a new kind.

## Consequences

The manual tag store gains a new schema version. Migration maps both `genre:X` and `custom:X` to the same tag `X`; when an addition and a suppression of the same track collapse onto one value, the addition wins, matching what the user saw before. An older player reads the new store as an unsupported schema and stays read-only. Library designs that show genre as its own facet follow this decision when adopted.
