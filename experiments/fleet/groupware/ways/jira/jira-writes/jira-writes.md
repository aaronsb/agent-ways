---
description: writing to Jira for the operator, such as a comment, transition, link or new issue on the team's Jira site
vocabulary: jira comment transition link epic create issue relates blocks focusedCommentId posting filing
pattern: \b(proja|projb)-\d+\b|\bjira\b
refire: 0.15
scope: agent
---
# Writing to Jira

The way we write to Jira for the operator. Every write appears under the operator's name, so it goes out only with the operator's approval of the exact text, usually relayed by the conductor.

- A comment opens with "Claude, posting for <operator's name>:". The description of a new issue opens with "Claude, filing for <operator's name>." The sweep brief skips changes that carry these openings, so they don't come back to the fleet as news.
- Before creating an issue, search the project for an existing one on the same subject. If one exists, report it instead of filing a duplicate. Name adjacent issues, and link them only when the operator approves.
- Link types on this site are named `Relates` and `Blocks`, not "relates to". The link call fails on any other name.
- Transition by id. Read the ids with `get` and `expand: ["transitions"]`, because they differ between projects and issue types.
- Report each write back with its URL. For a comment, use `https://<your-site>.atlassian.net/browse/<KEY>?focusedCommentId=<id>`, where the id comes from the comment's result.
- When closing an issue, compare the operator's reason with the issue's "Done when". Say which parts of it the closure doesn't confirm.
