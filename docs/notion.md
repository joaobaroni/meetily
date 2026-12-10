# Notion

Meetily can create a Notion page for each meeting, with the summary and, in a collapsed
"Transcript" section, the transcript with speaker names. It talks to the Notion API directly; no
automation service is needed. (To send meetings anywhere else, see [webhook.md](webhook.md).)

Nothing is sent until Notion is connected in **Settings → Integrations**.

## Setting it up

1. In Notion, open <https://www.notion.so/profile/integrations>, create an **internal**
   integration for your workspace and copy its secret. It needs the "Read content" and
   "Insert content" capabilities.
2. Open the database where meetings should go (or a page, if you prefer sub-pages). In its `•••`
   menu choose **Connections** and add the integration. Without this step Notion answers "not
   found".
3. Copy the link to that database or page (**Share → Copy link**).
4. In Meetily, open **Settings → Integrations**, paste the secret and the link, and press
   **Connect**. Meetily asks Notion whether the secret can reach that database or page and shows
   what it connected to.

To change the destination later, paste another link and press **Update**; the saved secret is
kept unless you paste a new one. **Disconnect** forgets the secret and the destination and leaves
existing Notion pages alone.

## When a page is created

- **Automatically**, each time a summary finishes generating, when "Send to Notion automatically
  when a summary is ready" is on. Regenerating a summary creates another page; the earlier page is
  not updated or removed.
- **Manually**, with **Send to Notion** next to the summary's Save and Copy buttons. This uses the
  last saved summary; save your edits first to include them.

Each delivery is attempted once. A failure is shown in the app while the meeting is open and
written to the log. If Notion does not answer in time, check Notion before sending again: the page
may have been created.

## What the page contains

- **Title**: the meeting title. In a database it fills the title column, whatever that column is
  called. No other column is filled in.
- A line with the recording date and time (this computer's time zone) and the speakers' names.
- The summary, as written.
- A collapsed **Transcript** heading with one line per transcript row: `[MM:SS] Speaker: words`.
  Left out when "Include the transcript in Notion" is off.

If Notion refuses a page with the transcript on it, Meetily creates the page again without the
transcript, says so on the page, and tells you.

Speaker names are whatever the meeting has at the moment of sending. If speakers are identified or
renamed afterwards, send the meeting again to get a page with the new names.

## Privacy

Meetings sent to Notion leave this computer and are stored in your Notion workspace. The
integration secret is saved in the app's settings on this computer, not encrypted; Meetily's own
log messages never include it, and it is never shown again in the app after you connect.

## Technical notes

- Requests use `Notion-Version: 2026-12-01` and send the page content as Notion-flavored Markdown
  (`markdown_version: "v2"`).
- A database link is resolved to the database's first data source. To target another data source
  of the same database, paste that data source's ID instead of the database link.
