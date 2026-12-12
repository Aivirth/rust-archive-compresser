# archive-compresser

A terminal application that turns each first-level folder in a root folder into
its own archive, with live progress.

## Language

**Archive**:
A single `.zip` or `.tar.gz` file containing one **Folder**.
_Avoid_: Output file, backup

**Folder**:
A first-level subdirectory of the **Root folder**. Each **Folder** becomes one **Archive**.
_Avoid_: Directory, item

**Root folder**:
The directory whose first-level subdirectories are archived.
_Avoid_: Source, input

**Output folder**:
The directory where **Archives** are written. Defaults to `<root folder>/archives`.
_Avoid_: Destination, target

**Archive settings**:
The values that determine how **Archives** are produced and where they go:
format, compression, whether a **Folder**'s name is kept as the archive root,
whether existing archives may be replaced, and the **Root folder** and
**Output folder** paths. The CLI calls these "options"; the UI and code call
them settings.
_Avoid_: Options, preferences, config

**Selection**:
The **Folders** chosen to become **Archives** in the next **Run**. Distinct from
the focused folder, which is only the row under the cursor.
_Avoid_: Checked items

**Scan**:
The background pass that measures each **Folder**'s file count and total size.
Its result is the folder size index.
_Avoid_: Crawl, walk

**Run**:
One archiving session over the **Selection**, from start until completion,
failure, or cancellation.
_Avoid_: Job, batch, operation

**Phase**:
The app's current top-level mode: indexing, selecting, running, or finished.
_Avoid_: Screen, mode

**Status**:
A **Folder**'s position in the archiving lifecycle, from waiting through done,
failed, canceled, or skipped.
_Avoid_: State

## Interface

**Folder table**:
The list of **Folders** with their sizes, **Status**, and selection markers.
_Avoid_: List, picker

**Settings pane**:
The controls for viewing and editing **Archive settings**. It sits beside the
**Folder table** in a wide terminal and on its own tab otherwise.
_Avoid_: Options panel, config, rail

**Pane**:
One of the two regions that can hold keyboard **Focus**: the **Folder table** or
the **Settings pane**.
_Avoid_: Panel, view

**Focus**:
The pane or control that currently receives keyboard input. Distinct from
**Selection**, which is about which **Folders** will be archived.
_Avoid_: Cursor, selection
