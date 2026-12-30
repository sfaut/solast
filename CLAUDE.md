# Solast

SQL parser of six engines, version by version, in Rust. It comes from [Prisme](https://github.com/sfaut/prisme), and knows nothing of it.

`README.md` is for the developer who uses it, `docs/GUIDE.md` for who writes code with it, language models included, `docs/DEVELOPER.md` for who changes it, `docs/CHANGELOG.md` for who follows its versions, the site (`site/`) for all of them. The decisions taken before its own repository are in Prisme, `docs/roadmaps/PARSER.md`.

## Rules

1. **Wide first, direct code**: written for the case at hand, made general when a second real case comes.
2. **One fact, one place.**
3. **Never a wrong read**: what is not recognised is told as such, and what a target engine does not have is an error.
4. **No mandatory dependency.**
5. A bound of version names the exact versions that were tried, read from the servers.
6. A form added goes with its line in `tests/fixtures/<engine>/forms.sql`.
7. Every example shown (README, guide, site) is run by a test.
8. **A change goes with every document that speaks of it**, in the same commit.
9. A change that a user can see gets its line in `docs/CHANGELOG.md`, under "Unreleased".

## Languages

The repository is in English: code, comments, documents, commit messages, tickets. Conversations with the maintainer are in French. Documents and comments state the decisions directly, without saying who took them.

## Git

Exception to the general "read-only" directive: in this repository, Claude Code makes the commits, and creates, merges and deletes local branches.

- One commit = one reason for change. Messages in English, in the imperative mood, starting with a capital letter, without a trailing period.
- Each change on a local branch, with an English name, merged into `master` with `--no-ff`, then deleted.
- **No push, no tag and no release without the agreement of the maintainer**, given for that one. No history rewriting.
