'use client';

import { useEffect, useState } from 'react';
import { toast } from 'sonner';
import { Loader2 } from 'lucide-react';
import { Switch } from '@/components/ui/switch';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { errorMessage } from '@/lib/errors';
import {
  connectNotion,
  DEFAULT_NOTION_SETTINGS,
  disconnectNotion,
  getNotionSettings,
  NotionSettings as Settings,
  setNotionOptions,
} from '@/lib/notion';

function destinationLabel(settings: Settings): string {
  const kind = settings.parent_kind === 'page' ? 'page' : 'database';
  return settings.parent_name ? `${kind} "${settings.parent_name}"` : `an untitled ${kind}`;
}

export function NotionSettings() {
  const [settings, setSettings] = useState<Settings>(DEFAULT_NOTION_SETTINGS);
  const [token, setToken] = useState('');
  const [target, setTarget] = useState('');
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let cancelled = false;
    getNotionSettings()
      .then((saved) => {
        if (cancelled) return;
        setSettings(saved);
        setTarget(saved.target);
      })
      .catch((error) => console.error('Failed to load Notion settings:', error))
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const run = async (action: () => Promise<Settings>, success: (saved: Settings) => string, failure: string) => {
    setBusy(true);
    try {
      const saved = await action();
      setSettings(saved);
      toast.success(success(saved));
      return saved;
    } catch (error) {
      toast.error(errorMessage(error, failure));
      return null;
    } finally {
      setBusy(false);
    }
  };

  const connect = async () => {
    const saved = await run(
      () => connectNotion(token, target),
      (next) => `Connected to ${destinationLabel(next)}`,
      'Could not connect to Notion',
    );
    if (saved) {
      // The secret is saved; it does not need to stay on screen.
      setToken('');
      setTarget(saved.target);
    }
  };

  const disconnect = async () => {
    const saved = await run(() => disconnectNotion(), () => 'Notion disconnected', 'Could not disconnect Notion');
    if (saved) {
      setToken('');
      setTarget('');
    }
  };

  const setOptions = (sendOnSummary: boolean, includeTranscript: boolean, success: string) =>
    run(() => setNotionOptions(sendOnSummary, includeTranscript), () => success, 'Failed to save Notion settings');

  if (loading) {
    return (
      <div className="animate-pulse">
        <div className="h-4 bg-gray-200 rounded w-1/4 mb-4"></div>
        <div className="h-8 bg-gray-200 rounded mb-4"></div>
      </div>
    );
  }

  const canConnect = target.trim() !== '' && (token.trim() !== '' || settings.connected);

  return (
    <div className="space-y-6">
      <div>
        <h3 className="text-lg font-semibold mb-4">Notion</h3>
        <p className="text-sm text-gray-600">
          Create a Notion page for each meeting, with the summary and, in a collapsed section, the transcript.
        </p>
        <ol className="text-sm text-gray-600 list-decimal pl-5 mt-3 space-y-1">
          <li>In Notion, create an internal integration at notion.so/profile/integrations and copy its secret.</li>
          <li>Open the database (or page) where meetings should go, then ••• → Connections → add that integration.</li>
          <li>Paste the secret and the link to that database or page below.</li>
        </ol>
      </div>

      <div className="space-y-3 p-4 border rounded-lg">
        <div className="text-sm">
          {settings.connected ? (
            <span className="text-green-700">Connected to {destinationLabel(settings)}</span>
          ) : (
            <span className="text-gray-600">Not connected</span>
          )}
        </div>

        <label htmlFor="notion-token" className="font-medium block">
          Integration secret
        </label>
        <Input
          id="notion-token"
          type="password"
          autoComplete="off"
          spellCheck={false}
          placeholder={settings.connected ? 'Saved. Paste a new secret only to replace it' : 'ntn_...'}
          value={token}
          onChange={(event) => setToken(event.target.value)}
        />

        <label htmlFor="notion-target" className="font-medium block">
          Database or page link
        </label>
        <Input
          id="notion-target"
          type="url"
          inputMode="url"
          autoComplete="off"
          spellCheck={false}
          placeholder="https://www.notion.so/..."
          value={target}
          onChange={(event) => setTarget(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === 'Enter' && canConnect && !busy) void connect();
          }}
        />

        <div className="flex items-center gap-2 flex-wrap">
          <Button size="sm" onClick={() => void connect()} disabled={busy || !canConnect}>
            {busy ? <Loader2 className="animate-spin" /> : null}
            {settings.connected ? 'Update' : 'Connect'}
          </Button>
          {settings.connected && (
            <Button variant="outline" size="sm" onClick={() => void disconnect()} disabled={busy}>
              Disconnect
            </Button>
          )}
        </div>
        <p className="text-xs text-gray-500">
          Connecting checks with Notion that the secret can reach that database or page. In a database, each meeting
          becomes a row; under a page, a sub-page.
        </p>
      </div>

      <div className="flex items-center justify-between p-4 border rounded-lg">
        <div className="flex-1">
          <div className="font-medium">Send to Notion automatically when a summary is ready</div>
          <div className="text-sm text-gray-600">
            Each generated or regenerated summary creates a new page. When off, use &quot;Send to Notion&quot; on a meeting.
          </div>
        </div>
        <Switch
          aria-label="Send to Notion automatically when a summary is ready"
          checked={settings.send_on_summary}
          onCheckedChange={(enabled) =>
            void setOptions(enabled, settings.include_transcript, enabled ? 'Automatic sending on' : 'Automatic sending off')
          }
          disabled={busy}
        />
      </div>

      <div className="flex items-center justify-between p-4 border rounded-lg">
        <div className="flex-1">
          <div className="font-medium">Include the transcript in Notion</div>
          <div className="text-sm text-gray-600">
            Add the full transcript with speaker names under a collapsed &quot;Transcript&quot; heading
          </div>
        </div>
        <Switch
          aria-label="Include the transcript in Notion"
          checked={settings.include_transcript}
          onCheckedChange={(enabled) =>
            void setOptions(settings.send_on_summary, enabled, enabled ? 'Transcript included' : 'Transcript left out')
          }
          disabled={busy}
        />
      </div>

      <div className="p-4 border rounded-lg bg-yellow-50">
        <div className="text-sm text-yellow-800">
          Meetings sent to Notion leave this computer and are stored in your Notion workspace. The integration secret
          is saved in this app&apos;s settings on this computer, not encrypted.
        </div>
      </div>
    </div>
  );
}
