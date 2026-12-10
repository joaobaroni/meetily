import { afterAll, afterEach, beforeEach, describe, expect, mock, test } from 'bun:test';
import { act, create, type ReactTestInstance, type ReactTestRenderer } from 'react-test-renderer';
import type { NotionSettings as Settings } from '../../src/lib/notion';
import { recordToasts } from '../fixtures/toast';

const originalCore = { ...await import('@tauri-apps/api/core') };
const originalSwitch = { ...await import('../../src/components/ui/switch') };
afterAll(() => {
  mock.module('@tauri-apps/api/core', () => originalCore);
  mock.module('../../src/components/ui/switch', () => originalSwitch);
});

// The switch is a plain button.
mock.module('../../src/components/ui/switch', () => ({
  Switch: (props: { checked?: boolean; onCheckedChange?: (checked: boolean) => void; 'aria-label'?: string; disabled?: boolean }) => (
    <button type="button" role="switch" aria-label={props['aria-label']} aria-checked={props.checked} disabled={props.disabled}
      onClick={() => props.onCheckedChange?.(!props.checked)} />
  ),
}));
let toast: Awaited<ReturnType<typeof recordToasts>>;

const LINK = 'https://www.notion.so/acme/Meetings-0123456789abcdef0123456789abcdef?v=1';
const disconnectedSettings: Settings = {
  connected: false, parent_kind: null, parent_name: '', target: '', send_on_summary: true, include_transcript: true,
};
const connectedSettings: Settings = {
  connected: true, parent_kind: 'data_source', parent_name: 'Meetings', target: LINK, send_on_summary: true, include_transcript: true,
};

let stored: Settings;
let connectError: string | null = null;
const invoke = mock(async (command: string, args?: Record<string, unknown>): Promise<unknown> => {
  if (command === 'get_notion_settings') return stored;
  if (command === 'connect_notion') {
    if (connectError) throw connectError;
    stored = { ...stored, connected: true, parent_kind: 'data_source', parent_name: 'Meetings', target: String(args?.target).trim() };
    return stored;
  }
  if (command === 'set_notion_options') {
    stored = { ...stored, send_on_summary: Boolean(args?.sendOnSummary), include_transcript: Boolean(args?.includeTranscript) };
    return stored;
  }
  if (command === 'disconnect_notion') {
    stored = { ...disconnectedSettings, send_on_summary: stored.send_on_summary, include_transcript: stored.include_transcript };
    return stored;
  }
  throw new Error(`Unexpected command: ${command}`);
});
mock.module('@tauri-apps/api/core', () => ({ ...originalCore, invoke }));
const { NotionSettings } = await import('../../src/components/NotionSettings');

let renderer: ReactTestRenderer | undefined;
async function settle() {
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
}
async function mount() {
  await act(async () => { renderer = create(<NotionSettings />); });
  await settle();
}
function instanceText(node: ReactTestInstance | string): string {
  return typeof node === 'string' ? node : node.children.map(instanceText).join('');
}
const allText = () => instanceText(renderer!.root);
const buttons = () => renderer!.root.findAll((n) => n.type === 'button');
const byLabel = (label: string) => buttons().find((n) => n.props['aria-label'] === label)!;
const byText = (text: string) => buttons().find((n) => instanceText(n) === text);
const input = (id: string) => renderer!.root.find((n) => n.type === 'input' && n.props.id === id);
async function press(node: ReactTestInstance | undefined) {
  expect(node).toBeDefined();
  expect(node!.props.disabled).toBeFalsy();
  await act(async () => { await node!.props.onClick(); });
  await settle();
}
async function type(id: string, value: string) {
  await act(async () => { input(id).props.onChange({ target: { value } }); });
}
const calls = (command: string) => invoke.mock.calls.filter(([name]) => name === command);

beforeEach(async () => {
  stored = { ...disconnectedSettings };
  connectError = null;
  invoke.mockClear();
  toast = await recordToasts();
});
afterEach(async () => {
  if (renderer) await act(async () => renderer!.unmount());
  renderer = undefined;
  toast.restore();
});

describe('Settings → Integrations → Notion', () => {
  test('starts disconnected and needs both a secret and a link to connect', async () => {
    await mount();
    expect(allText()).toContain('Not connected');
    expect(byText('Connect')!.props.disabled).toBe(true);
    expect(byText('Disconnect')).toBeUndefined();

    await type('notion-token', 'ntn_secret');
    expect(byText('Connect')!.props.disabled).toBe(true);
    await type('notion-target', LINK);
    expect(byText('Connect')!.props.disabled).toBe(false);
  });

  test('the secret field hides what is typed', async () => {
    await mount();
    expect(input('notion-token').props.type).toBe('password');
  });

  test('connecting sends the secret and link, then clears the secret from the screen', async () => {
    await mount();
    await type('notion-token', '  ntn_secret  ');
    await type('notion-target', LINK);
    await press(byText('Connect'));

    expect(calls('connect_notion')[0][1]).toEqual({ token: 'ntn_secret', target: LINK });
    expect(allText()).toContain('Connected to database "Meetings"');
    expect(toast.success).toHaveBeenCalledWith('Connected to database "Meetings"');
    expect(input('notion-token').props.value).toBe('');
    expect(input('notion-target').props.value).toBe(LINK);
    expect(byText('Update')).toBeDefined();
    expect(byText('Disconnect')).toBeDefined();
  });

  test('a failed connection shows the reason and keeps what was typed', async () => {
    await mount();
    connectError = 'Notion cannot see this page or database. Open it in Notion, then use the ••• menu → Connections to add your integration.';
    await type('notion-token', 'ntn_secret');
    await type('notion-target', LINK);
    await press(byText('Connect'));

    expect(toast.error).toHaveBeenCalledWith(connectError);
    expect(allText()).toContain('Not connected');
    expect(input('notion-token').props.value).toBe('ntn_secret');
    expect(input('notion-target').props.value).toBe(LINK);
  });

  test('when connected, the destination can be changed without retyping the secret', async () => {
    stored = { ...connectedSettings };
    await mount();
    expect(allText()).toContain('Connected to database "Meetings"');
    expect(input('notion-token').props.value).toBe('');
    expect(input('notion-target').props.value).toBe(LINK);

    const other = 'https://www.notion.so/acme/Other-fedcba9876543210fedcba9876543210';
    await type('notion-target', other);
    await press(byText('Update'));
    expect(calls('connect_notion')[0][1]).toEqual({ token: null, target: other });
  });

  test('a page destination and an untitled one are described as such', async () => {
    stored = { ...connectedSettings, parent_kind: 'page', parent_name: 'Reuniões' };
    await mount();
    expect(allText()).toContain('Connected to page "Reuniões"');
    await act(async () => renderer!.unmount());

    stored = { ...connectedSettings, parent_name: '' };
    await mount();
    expect(allText()).toContain('Connected to an untitled database');
  });

  test('disconnecting forgets the destination and clears the fields', async () => {
    stored = { ...connectedSettings, send_on_summary: false };
    await mount();
    await press(byText('Disconnect'));

    expect(calls('disconnect_notion')).toHaveLength(1);
    expect(allText()).toContain('Not connected');
    expect(input('notion-target').props.value).toBe('');
    expect(byText('Disconnect')).toBeUndefined();
    // Options survive a disconnect.
    expect(byLabel('Send to Notion automatically when a summary is ready').props['aria-checked']).toBe(false);
    expect(toast.success).toHaveBeenCalledWith('Notion disconnected');
  });

  test('each switch saves both options, changing only its own', async () => {
    stored = { ...connectedSettings };
    await mount();
    await press(byLabel('Send to Notion automatically when a summary is ready'));
    await press(byLabel('Include the transcript in Notion'));

    expect(calls('set_notion_options').map(([, args]) => args)).toEqual([
      { sendOnSummary: false, includeTranscript: true },
      { sendOnSummary: false, includeTranscript: false },
    ]);
    expect(byLabel('Send to Notion automatically when a summary is ready').props['aria-checked']).toBe(false);
    expect(byLabel('Include the transcript in Notion').props['aria-checked']).toBe(false);
    // Changing options does not disturb the connection.
    expect(allText()).toContain('Connected to database "Meetings"');
  });
});
