# Test data

Two corpora drive the data-driven tests in `tests\Tests.cs`. They are plain UTF-8 files so they can be reviewed and edited.

## `vi-syllables.tsv`

About 7,500 valid Vietnamese syllables, one per line: the Telex keys that type the syllable, a tab, and the expected Unicode text.

```
tieengs	tiếng
dduowngf	đường
```

- Source: single-syllable tokens from the `Viet74K` and `Viet39K` Vietnamese word lists (`duyet/vietnamese-wordlist`).
- Filtering: only syllables with a valid onset, nucleus and coda are kept, so loan words and abbreviations in those lists are excluded. A few entries in the dictionaries use a non-standard tone position or an invalid tone for the ending; those entries are excluded.
- Typing: the tone key is placed at the end of the syllable, as in standard Telex. Both tone placement styles (old and new) are accepted for the expected result.
- Test: every line is typed in Telex and Simplified Telex, with **Repeat key to undo** on and off, and must produce the expected text.

## `english-words.txt`

About 5,800 English words, one per line, that must stay exactly as typed.

- Source: the 6,000 most frequent words of `google-10000-english` (`first20hours/google-10000-english`, `usa-no-swears` list), common developer and tool names, and brand names.
- Filtering: words that become valid Vietnamese words in Telex on purpose (`its`, `now`, `sex`, `six`, `moon`, `car`, and similar) are not in the file. See "Known behaviors and trade-offs" in the README.
- Test, option off: each word is typed as is, in lower case, Capitalized and UPPER CASE, in Telex and Simplified Telex, and must come out unchanged.
- Test, option on (**Repeat key to undo**): each word is typed like an attentive user, who presses a key again whenever a wrong mark appears (`TypeLikeUser` in `tests\Tests.cs`), and must come out unchanged. Words with no doubled tone key (`ss`, `ff`, `rr`, `xx`, `jj`) must also come out right when typed blind, without any extra key press.

## Updating the corpora

1. Add a new word to `english-words.txt` (letters only, 3 or more).
2. Run `.\@build.ps1 -Tests`.
3. If the word fails, add it to `MoreEnglishWords` in `src\EnglishDetector.cs`, but first check that its Telex reading is not a common Vietnamese word and that it is not the beginning of a Vietnamese syllable typed in Telex. The `vi-syllables.tsv` corpus fails when a new English word breaks Vietnamese typing.

Keep the files in UTF-8 without a byte order mark, with one entry per line.
