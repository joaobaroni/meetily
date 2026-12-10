# Webhook

Meetily can send a meeting's summary and transcript to a URL you choose. Use it to push meetings
into other tools through an automation service (Make, n8n, Zapier) or your own endpoint, for
example to create a Notion page for every meeting.

Nothing is sent until you save a URL in **Settings → Integrations**.

To create Notion pages without an automation service in between, see [notion.md](notion.md).

## Setting it up

1. Create a webhook receiver in your automation tool and copy its URL.
2. In Meetily, open **Settings → Integrations**, paste the URL and press **Send test**. This posts a
   made-up sample meeting with the same fields as a real one, so the receiver can learn the fields.
3. Press **Save**.

The URL must start with `https://`. Plain `http://` is accepted only for a receiver on the same
computer (`localhost`, `127.0.0.1`, `::1`), such as a local n8n.

## When a meeting is sent

- **Automatically**, each time a summary finishes generating, when "Send automatically when a
  summary is ready" is on. Regenerating a summary sends the meeting again.
- **Manually**, with **Send to webhook** next to the summary's Save and Copy buttons. This sends the
  last saved summary; save your edits first to include them.

Each delivery is attempted once. A failure is shown in the app while the meeting is open and written
to the log; use **Send to webhook** to try again. Redirects are not followed.

## The request

`POST` to your URL with `Content-Type: application/json` and an `X-Meetily-Event` header carrying
the same value as `event`.

```json
{
  "event": "summary.completed",
  "sent_at": "2026-12-10T20:30:00Z",
  "app": { "name": "meetily", "version": "0.5.0" },
  "meeting": {
    "id": "meeting-...",
    "title": "Weekly sync",
    "created_at": "2026-12-10T19:00:00Z",
    "updated_at": "2026-12-10T20:29:58Z"
  },
  "summary_markdown": "## Decisions\n\n- ...",
  "speakers": ["Ana", "Noah"],
  "transcript_text": "[00:00] Ana: Bom dia.\n[00:04] Noah: Morning.",
  "transcript": [
    { "time": "[00:00]", "speaker": "Ana", "text": "Bom dia.", "start_seconds": 0.4, "end_seconds": 3.9 }
  ]
}
```

| Field | Notes |
| --- | --- |
| `event` | `summary.completed` (automatic), `meeting.sent` (manual) or `webhook.test` (Send test) |
| `sent_at`, `meeting.created_at`, `meeting.updated_at` | RFC 3339, UTC |
| `summary_markdown` | The summary without its title line. `null` when the meeting has no summary, or when the stored summary has no markdown form |
| `speakers` | Speaker names in order of first appearance. Empty until speakers are identified; unnamed speakers appear as `Speaker 1`, `Speaker 2`, ... |
| `transcript_text` | The whole transcript, one line per row: `[MM:SS] Speaker: words` |
| `transcript` | The same rows as objects. `speaker`, `start_seconds` and `end_seconds` can be `null` |

Every key is always present. `transcript_text` and `transcript` are `null` when "Include the
transcript" is off.

Speaker names are whatever the meeting has at the moment of sending. If speakers are identified or
renamed after the automatic delivery, send the meeting again to update the receiver.

## Privacy

A webhook sends meeting content off this computer to the service behind the URL. Most receivers
accept a POST from anyone who knows the URL, so treat it like a password. The URL is stored in the
app's settings on this computer, and Meetily's own log messages never include it.
