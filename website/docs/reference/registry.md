---
title: Registry
sidebar_position: 2
---

# Registry reference

Registry documents use `schema_version: 1`. The authoritative
[`registry.schema.json`](https://github.com/Daio-io/wax/blob/main/engine/crates/wax-contract/schemas/registry.schema.json)
permits unknown extension fields so publishers can preserve richer metadata.

```json
{
  "schema_version": 1,
  "components": [
    {
      "id": "ds.button",
      "symbol": "Button",
      "package": "@acme/design-system"
    }
  ],
  "tokens": [
    {
      "id": "color.primary",
      "key": "theme.colors.primary",
      "category": "color",
      "aliases": ["tokens.color.primary"],
      "value": "#3366ff"
    }
  ]
}
```

Components carry stable ids and symbols, with optional package/import identity,
targets, metadata, source associations, signatures, best practices,
deprecation, attachments, and typed detail gaps. Tokens carry stable ids and
keys plus optional aliases, category, canonical value, metadata, and details.
Known token categories are `color`, `spacing`, `typography`, `radius`,
`elevation`, `aspect_ratio`, and `unknown`. Registries also accept `ratio`
and `aspect-ratio` as input spellings for `aspect_ratio`.

### React named imports

Set `package` to the npm package name or to a specific subpath such as
`@acme/ui/badge`. Rediscovery preserves that value when the subpath in
`package.json` exports the component directly or through a re-export.

Scan prefers the exact import specifier when multiple registry entries share
a symbol. A subpath import can also match an entry for the package root. A
root import can match a registered subpath only when configured package
exports resolve that symbol through the module graph. Ambiguous root imports
are candidates; unverified exports remain unresolved.

### React default imports

Use the optional component field `react_default_imports` when a package
publishes the component as a default export at a documented subpath.

```json
{
  "schema_version": 1,
  "components": [
    {
      "id": "ds.button",
      "symbol": "Button",
      "package": "@mui/material",
      "react_default_imports": ["@mui/material/Button"]
    }
  ]
}
```

Both `import SaveButton from '@mui/material/Button'` and
`import { Button } from '@mui/material'` resolve to the same component.
Each subpath must be a literal specifier under the component's `package` and
may appear only once per registry. Local module resolution takes precedence.

`wax registry discover` records default subpaths from `package.json` exports
when the collected source proves they reach the same declaration as a public
root component. Rediscovery refreshes these generated bindings and preserves
any subpaths you added to the registry yourself.

Discovery records the generated specifiers in
`components[].details.discovered_react_default_imports`. This extension field
tracks which entries discovery owns: retain it when saving discovered output
so a later clean rediscovery can refresh or remove those generated imports
without removing creator supplied entries. An empty array means discovery
previously generated bindings and has since cleared them. Discovery emits the
`discover_package_manifest_damaged` warning when a package manifest cannot be
read as a valid JSON object; bindings depending on damaged package evidence
are retained until a clean rediscovery.

### Swift module exports

A publisher can add the optional root field `swift_module_exports` to a Swift
registry. Each module entry describes a pinned module version and asserts
complete coverage. List all importable names defined by that module in
`symbols` and all modules it re-exports in full in `reexports`. Both arrays
are required. Use an empty array when there are none. Names in each array
must be nonempty and unique.

For example, this synthetic registry records a component defined by
`AcmeControls` and also visible through `AcmeUI`.

```json
{
  "schema_version": 1,
  "components": [
    {"id": "ds.badge", "symbol": "StatusBadge", "package": "AcmeControls"}
  ],
  "swift_module_exports": {
    "AcmeControls": {"symbols": ["StatusBadge", "BadgeStyle"], "reexports": []},
    "AcmeUI": {"symbols": [], "reexports": ["AcmeControls"]}
  }
}
```

Record evidence from the public API and whole-module re-export declarations
for the pinned versions. A registry's component list can omit public
functions, types, or other names that compete with a registered component.
Update the evidence when the pinned module versions change and omit entries
whose complete exports you cannot establish.

For an unqualified component call with multiple whole-module imports, Wax
follows re-exports and requires coverage for every reachable module. A direct
import and a re-export of the same name from the same defining module count
as one owner. Wax attributes the call to the registry when the sole owner
matches the component's `package`. Competing owners or missing coverage
leave the import ambiguous.

### Inherited React props

A signature parameter named `...` represents a base type whose props the
component also accepts. The parameter's `type_text` is the base type as written
in source. A signature can list several inherited bases.

For native element props, discovery records `package: "react"` and the base
requires no gap. For `ComponentProps<typeof X>` in an intersection, when `X`
is imported, discovery records its import source in `package` and keeps a gap
for the individual props that it could not extract.

`wax component --compact` displays inherited props as
`param ...: React.ComponentProps<"div"> (from react)`.

React discovery extracts props from types such as `Shape<typeof defs>` when
`defs` is a constant object whose entries have a string-literal `type` field.
Discovery uses the object shape regardless of the helper type's name. It can
follow relative imports for objects, spreads, and enum value arrays within the
discovery roots. Unresolved entries or spreads leave a gap alongside the
extracted parameters.

### Token package identity

Set a token's optional `package` to require import evidence. For React, use
the npm package root and write the key as the exported binding and member path.
For example, this entry matches `b.blue9` after
`import { blue as b } from '@radix-ui/colors'`. It also matches
`palette.blue.blue9` after a namespace import from the same package.

```json
{
  "id": "radix.blue.9",
  "package": "@radix-ui/colors",
  "key": "blue.blue9",
  "category": "color"
}
```

For Compose, use the Kotlin package. The scanner recognizes named imports,
import aliases, package-qualified paths, and a single wildcard import.
For Swift, use the Swift module. The scanner recognizes visible module
qualifiers, selective imports, and a single module import. Basic scans can
only match unscoped tokens.

Token IDs are unique across the registry. Different packages can register the
same key or alias under distinct IDs. Leave `package` out to match an exact
source expression. When a name is registered with a package, matching that name
requires compatible origin evidence.

### React factory components

React registry discovery follows public runtime exports. A factory result can
qualify as a component through a source type annotation or assertion, a matched
public TypeScript declaration, or a local factory proven to return a JSX
component. Discovery reports partial details when it can identify the component
but cannot extract its public props.

### React compound components

React discovery includes statically assigned component members such as
`Input.Search` and `AppShell.Main` when it can prove both the parent and the
member are JSX-capable. A public re-export determines the parent spelling.
Discovery keeps the member's own source evidence and generates IDs with the JSX
path boundary intact, such as `ds.input.search`.

### React palette tokens

`wax registry discover` for React reads module-level `const` palettes exported
through a package's public entry points. It recognizes object and array literals
containing `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, or `color(display-p3 r g b)`
(optionally `/ alpha`) strings. Each recognized shade becomes a package-scoped
`color` token with source evidence. Named properties, nonnegative integer keys,
and array indices produce dotted keys like `blue.blue9`, `indexed.500`, and
`tuple.0`. With a matching package import, `indexed[500]` and `indexed['500']`
resolve to the same token. Unscoped tokens keep legacy exact-source matching.

Objects with spreads, computed keys, methods, shorthand, or duplicate keys are
skipped, as are arrays with spreads. Array holes and non-color values keep their
positions, so later colors retain their original indices. Rediscovery
refreshes a value only while it still equals the generated literal recorded in
`details.discovered_literal_value`; authored or cleared values are preserved.
A registry with only `tokens` (no `components`) is a valid scan input.

### Hard-coded corner radii

Wax reports these literals with category and context `radius`. A matching
canonical radius token value produces an exact migration candidate.

- **React** detects literal values in JSX inline styles for `borderRadius`,
  `borderTopLeftRadius`, `borderTopRightRadius`, `borderBottomLeftRadius`,
  `borderBottomRightRadius`, `borderStartStartRadius`, `borderStartEndRadius`,
  `borderEndStartRadius`, and `borderEndEndRadius`. It also detects Tailwind
  arbitrary radius values such as `rounded-[6px]`.
- **Compose** detects radius literals in `clip` and `cornerRadius` calls.
  `RoundedCornerShape`, `CutCornerShape`, `AbsoluteRoundedCornerShape`,
  `AbsoluteCutCornerShape`, and `CornerSize` report one site per direct
  argument with a radius literal, located at the literal. Nested calls such
  as `Modifier.clip(RoundedCornerShape(4.dp))` report the shape literal once.
  Compose interprets `RoundedCornerShape(50)` as a percentage. Wax records
  the bare integer `50` and applies its usual numeric matching rules.
- **SwiftUI** detects literals in `cornerRadius` and `clipShape` calls and
  labelled radius arguments on `RoundedRectangle`, `UnevenRoundedRectangle`,
  and `.rect(...)`. Recognized labels include `cornerRadius`, `radius`,
  `topLeadingRadius`, `topTrailingRadius`, `bottomLeadingRadius`, and
  `bottomTrailingRadius`. `.shadow(radius:)` is an elevation observation.

### CSS custom properties

React scans count literal `var(--name)` references in `.css` files under the
scan roots (respecting `ignore`) when the registry has an unscoped token whose
key is exactly `var(--name)`. A logical token can link ordered concrete
variants (light, dark, Display P3) by ID with `css_variants`. The logical entry
needs an unscoped `var(--name)` key and no `value`; each linked token must be a
same-category entry with a nonblank value. A reference counts once for the
logical token and never selects a mode, gamut, or value. Lookup returns the
links, and each linked ID can be retrieved from the same snapshot.

```json
{
  "tokens": [
    {
      "id": "css.blue-9",
      "key": "var(--blue-9)",
      "category": "color",
      "css_variants": ["blue.blue9", "blueDark.blue9", "blueP3.blue9", "blueDarkP3.blue9"]
    },
    {"id": "blue.blue9", "key": "blue.blue9", "category": "color", "package": "@radix-ui/colors", "value": "#0090ff"},
    {"id": "blueDark.blue9", "key": "blueDark.blue9", "category": "color", "package": "@radix-ui/colors", "value": "#0090ff"},
    {"id": "blueP3.blue9", "key": "blueP3.blue9", "category": "color", "package": "@radix-ui/colors", "value": "color(display-p3 0.247 0.556 0.969)"},
    {"id": "blueDarkP3.blue9", "key": "blueDarkP3.blue9", "category": "color", "package": "@radix-ui/colors", "value": "color(display-p3 0.247 0.556 0.969)"}
  ]
}
```

Only literal references in declaration values are counted. Property
definitions, comments, strings, selectors, at-rule preludes, CSS imports, the
cascade, CSS-in-JS and hard-coded CSS values are out of scope. A malformed
stylesheet reports a `parse_failed` gap and keeps references from its clean
declarations. Discovery preserves authored `css_variants` groups and their
targets.

### Tailwind v4 theme tokens

React discovery reads top-level `@theme` blocks in CSS under a discovery root,
such as `--root src/styling`. For example, `--color-main: var(--main)` becomes
`css.color-main` with key `var(--color-main)`, category `color`, and source
evidence at the declaration. Discovery resolves whole-value references against
top-level `:root` properties and then the theme declarations.

| Theme namespace | Registry category |
| --- | --- |
| `--color-` | `color` |
| `--spacing-`, `--spacing`, `--container-` | `spacing` |
| `--radius-` | `radius` |
| `--shadow-`, `--inset-shadow-`, `--drop-shadow-`, `--text-shadow-` | `elevation` |
| `--text-`, `--font-`, `--font-weight-`, `--tracking-`, `--leading-` | `typography` |
| `--aspect-` | `aspect_ratio` |
| `--blur-`, `--perspective-`, `--ease-`, `--animate-`, `--breakpoint-` | `unknown` |

Out of scope are `.dark` variants, Tailwind v3 config, and deriving the
`--spacing` scale from the base spacing token.

#### Tailwind utility classes

React scans count token references in `className` and `class` attributes and in
calls to `cn`, `clsx`, `classnames`, `classNames`, `cx`, `twMerge`,
`twJoin`, `cva`, and `tv`. Scans read static class text in strings and
templates. Within helper calls, `cn`, `clsx`, `classnames`, `classNames`,
and `cx` read class names from object keys and ignore the condition values,
while `cva` and `tv` read class names from configuration values. Scans count
only classes that appear whole in source, as Tailwind does: string
concatenation such as `"bg-" + tone` or `"bg-main" + "-hover"` is not
reconstructed, and fragments that touch another operand or interpolation
without whitespace are ignored.

| Utility examples | Theme namespaces in lookup order |
| --- | --- |
| `bg-`, `border-`, `ring-`, `fill-`, `from-` | `color` |
| `text-` | `text`, `color` |
| `shadow-`, `inset-shadow-`, `drop-shadow-`, `text-shadow-` | Matching shadow namespace, then `color` |
| `font-` | `font-weight`, `font` |
| `tracking-`, `leading-` | Matching namespace |
| `rounded-`, including side and corner utilities | `radius` |
| Padding, margin, gap, height, inset, translation, and related utilities | `spacing` |
| `w-`, `min-w-`, `max-w-` | `container`, `spacing` |
| `blur-`, `perspective-`, `aspect-`, `ease-`, `animate-` | Matching namespace |

For example, `hover:bg-main/50` references `var(--color-main)` when that token
is registered. Direct references such as `bg-[var(--chart-1)]` and
`bg-(color:--chart-1)` can match any registered unscoped CSS custom-property
token. A class can reference more than one token: `/` modifiers such as
`text-sm/(--body-leading)` or `bg-main/[var(--alpha)]` also count the
referenced property, and a named font-size modifier such as `text-sm/tight`
counts `var(--leading-tight)`. Default palette colors count only when
registered. An explicitly registered numeric token such as `--spacing-4` counts
for `p-4`, but deriving `p-4` from the base `--spacing` scale, fractions such
as `w-1/2`, and Tailwind v3 configuration are outside this scan's scope.

#### Token inference for Tailwind arbitrary values

React scans record literal arbitrary values such as `text-[10px]`,
`bg-[#fff]`, `p-[13px]`, `rounded-[6px]`, and `aspect-[4/3]` as hard-coded style candidates
even when the registry has no tokens. Wax compares them with canonical token
values using the same inference rules as inline React styles. Type hints such
as `color:` disambiguate the category, and unescaped underscores become spaces.

Wax skips values containing `var(`, `theme(`, `env(`, `calc(`, `url(`, or `--`
and utility/value combinations without a mapped style context, such as
`border-[3px]` or `grid-cols-[1fr_auto]`. Registered CSS variable references
still count as token references.

Publisher files normally live at `.wax/registries/<language-id>.json` and are
reviewed source. Consuming apps receive registry snapshots through `wax init`
and `wax sync`; global remembered sources and caches live under `~/.wax/`.

Search and exact detail have separate
[`registry-search.schema.json`](https://github.com/Daio-io/wax/blob/main/engine/crates/wax-contract/schemas/registry-search.schema.json),
[`registry-detail.schema.json`](https://github.com/Daio-io/wax/blob/main/engine/crates/wax-contract/schemas/registry-detail.schema.json),
and typed lookup-error schemas.

## Public catalogue discovery and installation

`wax registry find` lists public, configured, and remembered systems. It
matches IDs and names by substring. The public catalogue comes from
[`wax-registries`](https://github.com/Daio-io/wax-registries).

```bash
wax registry find shadcn --language react --format json
wax registry install shadcn --version 1
wax registry show public-shadcn-r1
```

| Operation | Behavior |
| --- | --- |
| Online find | Refreshes the catalogue index. On a public fetch or compatibility error, returns local rows and an incomplete `public_status` with exit status 0. |
| Offline find | Reads the cached index. With a cold cache, returns local rows and `offline_cache_miss`. |
| Install | Requires a positive revision. Verifies the index, definition, provenance, and all language registries at one commit. Offline install requires the index and bundle objects in cache. |
| Refresh | Verifies or refills the remembered revision. |

Find results keep their origin when names overlap. The `--language` filter
limits find results. Install remembers all languages in the revision as
`public-<id>-r<revision>` under `WAX_HOME` or `~/.wax/`. Reinstalling identical
data keeps the original commit. Conflicts fail without overwriting the
remembered entry.
[Find response schema](https://github.com/Daio-io/wax/blob/main/engine/crates/wax-contract/schemas/registry-catalog-find.schema.json).

## App setup and explicit revision selection

Pass a remembered ID to `wax init --non-interactive --design-system` along
with every requested `--language`. The bundle must include those languages.
The app config records the repository, commit, revision directory, and system.
Lock schema 3 adds the definition and registry digests.

Use `wax sync --design-system REMEMBERED_ID` to adopt a different revision
from the same system and repository. It verifies all required digests before
updating the config and lockfile and restores the config if the lock write
fails. This flag conflicts with `--upgrade`.
[Set up a public registry](../getting-started/initialize.md#initialize-from-an-exact-public-revision) · [Adopt a revision](../guides/registries.md#explicit-public-revision-adoption).
