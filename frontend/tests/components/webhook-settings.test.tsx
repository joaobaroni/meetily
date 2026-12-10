import { afterAll, afterEach, beforeEach, describe, expect, mock, test } from 'bun:test';
import { act, create, type ReactTestInstance, type ReactTestRenderer } from 'react-test-renderer';
import type { WebhookPreferences } from '../../src/lib/webhook';

const originalCore = { ...await import('@tauri-apps/api/core') };
const originalToast = { ...await import('sonner') };
const originalSwitch = { ...await import('../../src/components/ui/switch') };
afterAll(() => {
  mock.module('@tauri-apps/api/core', () => originalCore);
  mock.module('sonner', () => originalToast);
  mock.module('../../src/components/ui/switch', () => originalSwitch);
});

// The switch is a plain button.
mock.module('../../src/components/ui/switch', () => ({
  Switch: (props: { checked?: boolean; onCheckedChange?: (checked: boolean) => void; 'aria-label'?: string; disabled?: boolean }) => (
    <button type="button" role="switch" aria-label={props['aria-label']} aria-checked={props.checked} disabled={props.disabled}
      onClick={() => props.onCheckedChange?.(!props.checked)} />
  ),
}));
const toast = { error: mock(() => {}), success: mock(() => {}), info: mock(() => {}), warning: mock(() => {}) };
mock.module('sonner', () => ({ toast }));

let stored: WebhookPreferences;
let saveError: string | null = null;
let testError: string | null = null;
const invoke = mock(async (command: string, args?: Record<string, unknown>): Promise<unknown> => {
  if (command === 'get_webhook_preferences') return stored;
  if (command === 'set_webhook_preferences') {
    if (saveError) throw saveError;
    const next = (args as { preferences: WebhookPreferences }).preferences;
    stored = { ...next, url: next.url.trim() };
    return stored;
  }
  if (command === 'send_webhook_test') {
    if (testError) throw testError;
    return 200;
  }
  throw new Error(`Unexpected command: ${command}`);
});
mock.module('@tauri-apps/api/core', () => ({ ...originalCore, invoke }));
const { WebhookSettings } = await import('../../src/components/WebhookSettings');

let renderer: ReactTestRenderer | undefined;
async function settle() {
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
}
async function mount() {
  await act(async () => { renderer = create(<WebhookSettings />); });
  await settle();
}
function instanceText(node: ReactTestInstance | string): string {
  return typeof node === 'string' ? node : node.children.map(instanceText).join('');
}
const allText = () => instanceText(renderer!.root);
const buttons = () => renderer!.root.findAll((n) => n.type === 'button');
const byLabel = (label: string) => buttons().find((n) => n.props['aria-label'] === label)!;
const byText = (text: string) => buttons().find((n) => instanceText(n) === text)!;
const urlInput = () => renderer!.root.find((n) => n.type === 'input');
async function press(node: ReactTestInstance) {
  expect(node).toBeDefined();
  expect(node.props.disabled).toBeFalsy();
  await act(async () => { await node.props.onClick(); });
  await settle();
}
async function typeUrl(value: string) {
  await act(async () => { urlInput().props.onChange({ target: { value } }); });
}
const calls = (command: string) => invoke.mock.calls.filter(([name]) => name === command);

beforeEach(() => {
  stored = { url: '', send_on_summary: true, include_transcript: true };
  saveError = null;
  testError = null;
  invoke.mockClear();
  toast.success.mockClear();
  toast.error.mockClear();
});
afterEach(async () => {
  if (renderer) await act(async () => renderer!.unmount());
  renderer = undefined;
});

describe('Settings → Integrations → Webhook', () => {
  test('starts off, with nothing to save or test', async () => {
    await mount();
    expect(allText()).toContain('Webhook is off');
    expect(urlInput().props.value).toBe('');
    expect(byText('Save').props.disabled).toBe(true);
    expect(byText('Send test').props.disabled).toBe(true);
    expect(calls('set_webhook_preferences')).toHaveLength(0);
  });

  test('saving a URL turns the webhook on and keeps the other preferences', async () => {
    await mount();
    await typeUrl(' https://hooks.example.com/catch/1 ');
    expect(allText()).toContain('Not saved yet');
    await press(byText('Save'));

    expect(calls('set_webhook_preferences')[0][1]).toEqual({
      preferences: { url: 'https://hooks.example.com/catch/1', send_on_summary: true, include_transcript: true },
    });
    expect(allText()).toContain('Webhook is on');
    expect(urlInput().props.value).toBe('https://hooks.example.com/catch/1');
    expect(byText('Save').props.disabled).toBe(true);
    expect(toast.success).toHaveBeenCalledWith('Webhook URL saved');
  });

  test('a URL the backend rejects is reported and not treated as saved', async () => {
    await mount();
    saveError = 'Use an https:// URL. Plain http:// is only accepted for a receiver on this computer (localhost).';
    await typeUrl('http://example.com/hook');
    await press(byText('Save'));

    expect(toast.error).toHaveBeenCalledWith(saveError);
    expect(allText()).toContain('Not saved yet');
    expect(urlInput().props.value).toBe('http://example.com/hook');
  });

  test('clearing the URL turns the webhook off', async () => {
    stored = { url: 'https://hooks.example.com/catch/1', send_on_summary: false, include_transcript: true };
    await mount();
    expect(allText()).toContain('Webhook is on');
    await typeUrl('');
    await press(byText('Save'));

    expect(calls('set_webhook_preferences')[0][1]).toEqual({
      preferences: { url: '', send_on_summary: false, include_transcript: true },
    });
    expect(allText()).toContain('Webhook is off');
    expect(toast.success).toHaveBeenCalledWith('Webhook turned off');
  });

  test('switches save at once with the saved URL, not the one being typed', async () => {
    stored = { url: 'https://hooks.example.com/catch/1', send_on_summary: true, include_transcript: true };
    await mount();
    await typeUrl('https://hooks.example.com/catch/2');
    await press(byLabel('Send automatically when a summary is ready'));
    await press(byLabel('Include the transcript'));

    expect(calls('set_webhook_preferences').map(([, args]) => args)).toEqual([
      { preferences: { url: 'https://hooks.example.com/catch/1', send_on_summary: false, include_transcript: true } },
      { preferences: { url: 'https://hooks.example.com/catch/1', send_on_summary: false, include_transcript: false } },
    ]);
    expect(byLabel('Send automatically when a summary is ready').props['aria-checked']).toBe(false);
    expect(byLabel('Include the transcript').props['aria-checked']).toBe(false);
    // The draft is still there, still unsaved.
    expect(urlInput().props.value).toBe('https://hooks.example.com/catch/2');
    expect(allText()).toContain('Not saved yet');
  });

  test('send test posts the sample to the URL being typed, saved or not', async () => {
    stored = { url: '', send_on_summary: true, include_transcript: false };
    await mount();
    await typeUrl('https://hooks.example.com/catch/9');
    await press(byText('Send test'));

    expect(calls('send_webhook_test')[0][1]).toEqual({ url: 'https://hooks.example.com/catch/9', includeTranscript: false });
    expect(toast.success).toHaveBeenCalledWith('Test delivered (HTTP 200)');
    expect(calls('set_webhook_preferences')).toHaveLength(0);
  });

  test('a failed test shows the reason from the backend', async () => {
    await mount();
    testError = 'The webhook answered with HTTP 404';
    await typeUrl('https://hooks.example.com/missing');
    await press(byText('Send test'));

    expect(toast.error).toHaveBeenCalledWith('The webhook answered with HTTP 404');
    expect(toast.success).not.toHaveBeenCalled();
  });
});
