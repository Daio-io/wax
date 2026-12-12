{{task}}

Use the {{systemName}} design system that is already in this repository for every
UI element it provides. Before you finish, make sure `npm run typecheck` reports no
errors in the files you created or changed.

Use Wax to find and inspect design-system components and tokens before you
implement them. Follow the workflow in `.agents/skills/wax-search/SKILL.md`, and
pass `--design-system {{selector}} --language {{language}}` to `wax search`,
`wax component`, and `wax token`. Always use `--compact` output on every Wax
command that accepts it. Read the design system's source only when Wax does not
have a fact you need.
