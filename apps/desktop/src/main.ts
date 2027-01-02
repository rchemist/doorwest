// 맥 작업대 셸: 통합 제목 표시줄·형식별 명령 영역·문서 탭·쪽 목록·AI 패널·상태 막대와
// 네이티브 이벤트(메뉴·열기·창 닫기)를 잇는다.
// 모바일 앱(apps/mobile)과 화면·CSS를 공유하지 않는다(설계 원칙: 환경별 최적화).
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

import { openAbout } from './about';
import { openAgentsDialog } from './agents-dialog';
import { macMenu, menuKind, readMenus } from './app-menu';
import { openGlmSettings } from './glm-settings';
import { openLocalSettings } from './local-settings';
import { bindMail } from './ai-mail';
import { AiPanel } from './ai-panel';
import { createCommandArea, type CommandArea } from './command-area';
import type { OfficeCommandArea } from './office-command-area';
import { HWP_FORMAT_TOGGLES, HWP_FORMAT_VALUES, HWP_TOOLBOX } from './commands';
import { confirmDialog, notice, textDialog } from './dialog';
import { confirmUnlocked, pickSaveAs, runExport } from './export';
import { extensionOf, isCross, modernOf } from './export-formats';
import { canUpload, checkGoogle, forgetLink, linkOf, openFromGoogle, signOutGoogle, uploadToGoogle } from './google';
import { Home, type HomeFacts } from './home';
import type { HomeRecord } from './home-model';
import { saveFirstPage } from './home-capture';
import { HwpEditor, NoLockedCopy, type Unlock } from './hwp-editor';
import type { StudioInstance } from './hwp-sdk';
import { startMcpBridge } from './mcp-bridge';
import { HistoryPanel } from './history-panel';
import { searchTerms } from './compare-text';
import { parseStudioId } from './menu-model';
import { UnsupportedViewer, type DocEditor } from './editors';
import { warmFormats } from './office-warm';
import { startUpdates } from './update';
import { TemplateFill, rememberTemplate, templateOf, type Template } from './templates';
import type { PickedFile } from './ai-client';
import { isOfficeKind, officeBlank, officeKindOf, type OfficeKind } from './office';
import { OfficeEditor } from './office-editor';
import { PdfEditor } from './pdf/pdf-editor';
import { maskHooks } from './pdf/pdf-mask';
import { PdfPageList } from './pdf/pdf-page-list';
import { quietStudioAutosave } from './draft-legacy';
import { Recovery } from './recovery';
import { currentLang, t, tx } from './i18n';
import { svg } from './icons';
import {
  openDocByPath,
  pickOpen,
  pickPdfPath,
  pickSavePath,
  pendingOpenPaths,
  recentList,
  readDoc,
  saveDoc,
  saveDocAs,
  saveDocNew,
  printPdfBytes,
  checkDoc,
  keepDoc,
  originalNews,
  setUnsaved,
  forceCloseWindow,
  type DocRecord,
  exportWrite,
} from './store';
import { folderOf, isWindows } from './platform';
import { printDocument, type PrintMode } from './print';
import { offerRelock } from './relock-banner';
import { askingPassword, passwordAsker } from './save-password';
import { SaveCancelled } from './save-protection';
import { Statusbar } from './statusbar';
import { Thumbnails } from './thumbnails';
import { Titlebar } from './titlebar';
import { TabBar, type Tab } from './tabs';

// ── 오류 번역(Rust 안정 코드 → 화면 문구) ──────
const ERROR_TEXT: Record<string, string> = {
  not_found: '파일을 찾을 수 없습니다',
  too_large: '파일이 너무 큽니다',
  io: '파일을 읽지 못했습니다',
  not_absolute: '잘못된 경로입니다',
  read_only: '읽기 전용 파일이라 저장하지 못했습니다. 다른 이름으로 저장해 주세요',
  in_use: '다른 프로그램이 파일을 열고 있어 저장하지 못했습니다. 그 프로그램을 닫고 다시 저장해 주세요',
  disk_full:
    '저장할 공간이 부족해 저장하지 못했습니다. 공간을 비운 뒤 다시 저장해 주세요. 바꾼 내용은 화면에 남아 있습니다',
  write_denied:
    '문서를 저장하지 못했습니다. 보안 프로그램이 쓰기를 막았거나 쓸 권한이 없을 수 있습니다. 바꾼 내용은 화면에 남아 있습니다',
};
const errorText = (code: unknown): string => t(ERROR_TEXT[String(code)] ?? '파일을 읽지 못했습니다');

// 편집기의 자동 저장 대신 앱이 보관한다(recovery.ts). studio가 뜨기 전에 끈다.
quietStudioAutosave(localStorage);

// ── 화면 조각 ──────────────────────────────────
const hostEl = document.getElementById('host') as HTMLElement;
const homeEl = document.getElementById('home') as HTMLElement;
const appEl = document.getElementById('app') as HTMLElement;

const newTabBtn = document.getElementById('new-tab') as HTMLButtonElement;
newTabBtn.title = t('새 탭');
newTabBtn.setAttribute('aria-label', t('새 탭'));
newTabBtn.innerHTML = svg('plus');

const tabs = new TabBar(
  document.getElementById('tabs') as HTMLElement,
  hostEl,
  homeEl,
);
const aiPanel = new AiPanel(document.getElementById('ai-panel') as HTMLElement, tabs, (path) => {
  void openPath(path);
});
const titlebar = new Titlebar({
  onSearch: () => tabs.active()?.editor.exec('find'),
  onToggleAi: () => aiPanel.toggle(),
  onHomeQuery: (query) => home.setQuery(query),
  onToggleVersions: () => history.toggle(),
});
aiPanel.onToggled = (open) => {
  titlebar.setAiOpen(open);
  if (open) history.close();
};
(document.getElementById('titlebar-host') as HTMLElement).append(titlebar.element);

const commandHooks = {
  onSave: () => void saveActiveTab(),
  onPrint: (mode: PrintMode) => {
    const tab = tabs.active();
    if (tab) void printTab(tab, mode);
  },
  onRan: () => refreshMenu(),
};
const hwpCommands = createCommandArea('hwp', commandHooks);
// Office 형식들은 영역 하나를 같이 쓴다.
const officeCommands = createCommandArea('docx', commandHooks) as OfficeCommandArea;
const pdfCommands = createCommandArea('pdf', commandHooks);
const otherCommands = createCommandArea('other', commandHooks);
const commandAreas: CommandArea[] = [hwpCommands, officeCommands, pdfCommands, otherCommands];
(document.getElementById('cmd-host') as HTMLElement).append(...commandAreas.map((area) => area.element));

const thumbs = new Thumbnails();
const pdfPages = new PdfPageList();
(document.getElementById('thumbs-host') as HTMLElement).append(thumbs.element, pdfPages.element);

const statusbar = new Statusbar();
(document.getElementById('statusbar-host') as HTMLElement).append(statusbar.element);
// 구독 한도는 상태 막대의 빈자리 앞에 둔다.
statusbar.element.querySelector('.tb-spring')?.before(aiPanel.usage);
const history = new HistoryPanel(document.getElementById('history-panel') as HTMLElement, {
  tab: () => tabs.active(),
  unsaved: unsavedBytes,
  reload: async (tab) => {
    const index = tabs.list().indexOf(tab);
    const path = tab.record.path;
    const hwp = hwpOf(tab);
    const sealed = hwp?.sealed ?? false;
    const password = hwp?.documentPassword;
    removeTab(tab);
    if (sealed) reopening = { path, unlock: { password, otherwise: 'ask', keep: true } };
    let again: Tab | null;
    try {
      again = await openPath(path, undefined, false);
    } finally {
      reopening = null;
    }
    if (!again) return;
    tabs.moveTo(again, index);
    const opened = hwpOf(again);
    await opened?.whenLoaded();
    if (opened?.resealed) notice(t('이 버전에는 암호가 없습니다. 저장하면 다시 암호를 겁니다'));
  },
  outside: (tab, code) => {
    if (!(code in OUTSIDE)) return false;
    void askOutside(tab, code);
    return true;
  },
  hideAi: () => {
    if (!(document.getElementById('ai-panel') as HTMLElement).hidden) aiPanel.toggle();
  },
  opened: (open) => titlebar.setVersionsOpen(open),
  password: (tab) =>
    tab.editor instanceof PdfEditor || tab.editor instanceof HwpEditor ? tab.editor.documentPassword : undefined,
  goTo: (tab, place, side) => {
    const editor = tab.editor;
    if (editor instanceof HwpEditor) {
      void editor.showChange(place, side);
    } else if (editor instanceof OfficeEditor) {
      if (place.sheet !== undefined) void editor.showCell(place.sheet, place.cell);
      else if (place.slide !== undefined) void editor.showPart(place.slide - 1);
      else if (side) editor.showText(searchTerms(side).at(-1) ?? '');
    }
  },
});


// 맥의 시스템 메뉴는 열 때 물어볼 수 없어, 바뀔 만한 때마다 다시 맞춘다. Windows 메뉴는 열 때 읽는다.
const systemMenu = isWindows ? null : macMenu(() => tabs.active());
const refreshMenu = (): void => systemMenu?.request();

const hwpOf = (tab: Tab | null): HwpEditor | null => {
  const editor = tab?.editor;
  return editor instanceof HwpEditor ? editor : null;
};

/** 활성 탭이 바뀌면 셸 전체(제목·명령 영역·쪽·상태)를 다시 깐다. */
function syncShell(): void {
  const tab = tabs.active();
  // 열린 문서가 앞에 없으면 홈이다: 왼쪽 패널·명령 영역을 걷고 홈을 새로 읽는다.
  const toHome = tab === null;
  if (appEl.classList.contains('is-home') !== toHome) {
    appEl.classList.toggle('is-home', toHome);
    if (toHome) void home.show();
  }
  titlebar.setDoc(tab?.record ?? null, tab?.editor.isDirty() ?? false);
  titlebar.setMenu(menuKind(tab), () => readMenus(tabs.active()));
  refreshMenu();
  for (const area of commandAreas) area.setTab(tab);
  thumbs.setTab(tab);
  pdfPages.setTab(tab);
  void statusbar.setTab(tab);
  history.tabChanged();
}

/** 앞 탭이 Office 문서면 입력 자리를 돌려준다. AI 패널에 적는 중이면 가만둔다. */
function focusOffice(): void {
  const editor = tabs.active()?.editor;
  if (editor instanceof OfficeEditor && !document.activeElement?.closest('#ai-panel')) editor.focus();
}

// ── 열기 ───────────────────────────────────────
/** 연 탭(이미 열려 있으면 그 탭)을 돌려준다. 못 열면 report에 오류 코드를 주고 null. */
async function openPath(
  path: string,
  report: (code: unknown) => void = (code) => notice(errorText(code)),
  /** 사람이 연 것이면 남은 임시 보관본을 알린다. */
  offer = true,
): Promise<Tab | null> {
  const show = (tab: Tab): Tab => {
    tabs.activate(tabs.list().indexOf(tab));
    return tab;
  };
  const existing = tabs.findByPath(path);
  if (existing) return show(existing);
  let record: DocRecord;
  try {
    record = await openDocByPath(path);
  } catch (e) {
    report(e);
    return null;
  }
  // 기록의 경로는 정규화돼 있어 준 경로와 다를 수 있다. 이미 열린 파일은 다시 읽지 않는다 —
  // 읽기가 밖에서 바뀜을 보는 기준을 새로 잡는다.
  const same = tabs.findByPath(record.path);
  if (same) return show(same);
  const bytes = await readDoc(record.id).catch(() => null);
  if (bytes === null) {
    report('io');
    return null;
  }
  const tab = await openRecord(record, new Uint8Array(bytes));
  if (tab && offer) void recovery.offerFor(tab);
  return tab;
}

// ── 새 문서 ─────────────────────────────────────
// 빈 HWPX 서식(public/templates/blank.hwpx, 엔진이 만든 빈 문서)을 경로 없는 탭으로 연다.
// 처음 저장할 때 위치를 묻는다(saveTab → saveTabAs).
let untitledCount = 0;

// Office 빈 문서는 엔진이 만든다(office_blank).
async function newDocument(
  format: 'hwpx' | 'hwp' | OfficeKind = 'hwpx',
  title?: string,
): Promise<Tab | null> {
  let bytes: Uint8Array;
  try {
    if (isOfficeKind(format)) {
      bytes = new Uint8Array(await officeBlank(format));
    } else {
      const res = await fetch('templates/blank.hwpx');
      if (!res.ok) throw new Error(String(res.status));
      bytes = new Uint8Array(await res.arrayBuffer());
    }
  } catch {
    notice(t('새 문서를 만들지 못했습니다'));
    return null;
  }
  return openUntitled(bytes, format, title);
}

/** 바이트를 경로 없는 새 문서로 연다. */
function openUntitled(bytes: Uint8Array, format: DocRecord['kind'], title?: string): Promise<Tab | null> {
  untitledCount += 1;
  const base = untitledCount === 1 ? t('제목 없음') : `${t('제목 없음')} ${untitledCount}`;
  const record: DocRecord = {
    id: `untitled-${Date.now()}-${untitledCount}`,
    path: '',
    name: `${title ?? base}.${format}`,
    kind: format,
    openedAt: Date.now(),
    savedAt: null,
  };
  return openRecord(record, bytes);
}

/** 고른 템플릿을 새 문서로 연다. `request`가 있으면 AI에게 채우게 한다. */
async function startTemplate(template: Template, format: Template['formats'][number], request: string | null, files: PickedFile[]): Promise<void> {
  const fill = await TemplateFill.open(template, format);
  const tab = await openUntitled(await fill.blank(), format, template.title);
  if (!tab) return;
  rememberTemplate(tab.docId, fill);
  if (request !== null) aiPanel.ask(request, files);
}

/** 구글의 고르기 창에서 고른 문서를 연다. */
const openGoogle = (): Promise<void> =>
  openFromGoogle({
    openUntitled: async (bytes, format, title) => (await openUntitled(bytes, format, title))?.docId ?? null,
  });

/** 지금 내용을 구글 드라이브에 올린다. 올리면 저장한 것으로 본다(파일이 따로 있는 문서는 그대로 둔다). */
async function uploadTab(tab: Tab): Promise<boolean> {
  const { kind, name } = tab.record;
  if (!canUpload(kind)) {
    notice(t('DOCX, XLSX, PPTX 문서만 올릴 수 있습니다. HWP 문서는 먼저 DOCX로 내보내 주세요'));
    return false;
  }
  const send = async (): Promise<void> => {
    const bytes = await uploadToGoogle({ docId: tab.docId, name, format: kind, bytes: () => tab.editor.exportBytes() });
    if (!bytes) throw new SaveCancelled();
    if (isUntitled(tab)) await tab.editor.markSaved(bytes);
  };
  try {
    // 파일이 있는 문서는 파일에 저장한 것이 아니므로 임시 보관본을 남긴다.
    await (isUntitled(tab) ? keepingDraft(tab, send) : send());
    return true;
  } catch (e) {
    noticeSaveFailure(e);
    return false;
  } finally {
    onDirtyChanged();
  }
}

/** 구글에서 연, 파일이 없는 문서의 저장: 어디에 둘지 먼저 묻는다. */
async function saveLinked(tab: Tab): Promise<boolean> {
  const choice = await confirmDialog({
    title: t('어디에 저장할까요?'),
    message: t('구글에서 연 문서입니다. 고친 내용은 올리거나 저장해야 남습니다.'),
    buttons: [t('구글 드라이브에 올리기…'), t('이 컴퓨터에 저장…'), t('취소')],
  });
  if (choice === 0) return uploadTab(tab);
  return choice === 1 ? saveTabAs(tab) : false;
}

/** "내 템플릿": 고른 문서의 사본을 열고, 모양은 두고 내용만 새로 쓰게 할 말을 적어 둔다. */
async function useOwnTemplate(): Promise<void> {
  const [path] = (await pickOpen()) ?? [];
  if (!path) return;
  try {
    const record = await openDocByPath(path);
    if (record.kind === 'pdf') {
      notice(t('PDF는 템플릿으로 쓸 수 없습니다'));
      return;
    }
    const bytes = new Uint8Array(await readDoc(record.id));
    const title = record.name.replace(/\.[^.]+$/, '');
    if (await openUntitled(bytes, record.kind, tx('{name} 사본', { name: title }))) {
      aiPanel.prefill(t('이 문서의 모양과 차례는 그대로 두고 내용을 새로 써 줘. 새 내용: '));
    }
  } catch (e) {
    notice(errorText(e));
  }
}

/** 저장하지 않은 내용이 있으면 그 바이트. */
async function unsavedBytes(tab: Tab): Promise<Uint8Array | undefined> {
  const hwp = hwpOf(tab);
  const dirty = hwp ? await hwp.isDirtyNow() : tab.editor.isDirty();
  if (!dirty) return undefined;
  if (!hwp) return tab.editor.exportBytes();
  try {
    return await hwp.copyBytes();
  } catch (e) {
    if (e instanceof NoLockedCopy) notice(t('암호를 몰라 지금 내용의 사본을 남기지 못합니다. 먼저 저장해 주세요'));
    throw e;
  }
}

/** 저장이 받은 원본을 처음 보관했으면 한 번 알린다. */
async function tellOriginal(tab: Tab): Promise<void> {
  if (await originalNews(tab.record.id).catch(() => false)) {
    notice(t('받은 원본을 보관했습니다. "지난 버전"에서 볼 수 있습니다'));
  }
}

/** 아직 파일로 저장한 적 없는 새 문서인가. */
function isUntitled(tab: Tab): boolean {
  return tab.record.path === '';
}

/** 이미 읽은 문서를 새 탭에 연다(파일에서 연 문서·새 문서 공용). */
async function openRecord(record: DocRecord, bytes: Uint8Array): Promise<Tab | null> {
  const office = officeKindOf(record.kind);
  const editor: DocEditor =
    record.kind === 'hwp' || record.kind === 'hwpx'
      ? takeSpareHwp()
      : office
        ? new OfficeEditor(office)
        : record.kind === 'pdf'
          ? new PdfEditor()
          : new UnsupportedViewer(record.kind, record.name);
  editor.onDirty(() => onDirtyChanged());
  // 편집기 컨테이너를 먼저 문서에 붙이고 load한다 — studio SDK는 주어진 컨테이너 안에
  // iframe을 만들므로, 붙이지 않은(문서 밖) 컨테이너에서는 iframe이 아예 내비게이션을
  // 시작하지 않아 load 이벤트가 영영 오지 않는다(WebKit 관찰).
  const tab = tabs.add(record, editor);
  // studio가 가로채 넘긴 수명주기 단축키(Cmd+S 등)는 네이티브 메뉴와 같은 흐름으로 돌린다.
  editor.onHostShortcut?.((commandId) => void handleHostShortcut(commandId, tab));
  if (editor instanceof HwpEditor) editor.askPassword = passwordAsker(() => tab.record.name);
  if (editor instanceof HwpEditor && reopening?.path === record.path) editor.unlock = reopening.unlock;
  if (editor instanceof OfficeEditor) {
    editor.recover = () => recovery.lastContent(tab);
    editor.keepDraft = () => recovery.keep(tab);
    editor.onStatusChanged(() => {
      if (tabs.active() === tab) void statusbar.refresh();
      const pos = editor.position;
      if (pos) rememberView(tab, pos.part, pos.parts);
    });
  }
  if (editor instanceof PdfEditor) {
    editor.onState(() => {
      if (tabs.active() === tab) void statusbar.refresh();
    });
    editor.onVisiblePageChanged((page, pageCount) => {
      if (tabs.active() === tab) void statusbar.refresh();
      rememberView(tab, page, pageCount);
    });
  }
  const hwp = hwpOf(tab);
  if (hwp) {
    // 서식 막대·상태 막대를 캐럿 이동에도 따라가게 한다(클릭·키 입력 뒤 다시 읽기).
    const refreshSoon = () => {
      window.setTimeout(() => {
        if (tabs.active() === tab) {
          void statusbar.refresh();
          thumbs.refresh();
        }
      }, 350);
    };
    hwp.container.addEventListener('pointerup', refreshSoon);
    hwp.container.addEventListener('keyup', refreshSoon);
    hwp.onFormatChanged(() => {
      if (tabs.active() === tab) void statusbar.refresh();
      refreshMenu();
    });
    hwp.onInteraction(refreshMenu);
    hwp.onContentChanged(refreshMenu);
    // 상태 막대의 "n / m쪽"은 화면에 보이는 쪽을 따른다.
    hwp.onVisiblePageChanged((page, pageCount) => {
      if (tabs.active() === tab) void statusbar.refresh();
      rememberView(tab, page, pageCount);
    });
  }
  try {
    await editor.load(bytes, record.name);
  } catch (e) {
    // 암호를 묻다가 그만뒀거나 그 사이 탭을 닫았으면 알릴 것이 없다.
    if (!(e instanceof Error && e.message === 'cancelled') && tabs.list().includes(tab)) notice(t('파일을 읽지 못했습니다'));
    tabs.remove(tab);
    return null;
  }
  syncShell();
  focusOffice();
  if (editor instanceof HwpEditor) warmSpareHwp();
  if (editor instanceof HwpEditor) void offerRelock(editor, () => tab.record, () => saveTab(tab));
  scheduleFirstPage(tab, 1800);
  return tab;
}

// ── 홈: 첫 쪽 그림·보던 쪽 ─────────────────────
// 문서를 열 때와 저장한 뒤에 1쪽을 작은 PNG로 떠 둔다. 뒤에서 한참 쉰 뒤 돌고, 탭을 닫으면
// 그만둔다 — 열기·저장은 이것을 기다리지 않는다. 경로 없는 새 문서는 첫 저장 뒤부터 뜬다.
const firstPageTimers = new Map<Tab, ReturnType<typeof setTimeout>>();

function scheduleFirstPage(tab: Tab, delayMs: number): void {
  if (isUntitled(tab)) return;
  const old = firstPageTimers.get(tab);
  if (old !== undefined) clearTimeout(old);
  firstPageTimers.set(
    tab,
    setTimeout(() => {
      firstPageTimers.delete(tab);
      const alive = (): boolean => tabs.list().includes(tab);
      const id = tab.record.id;
      void saveFirstPage(id, tab.editor, alive).then((ok) => {
        if (ok) home.thumbChanged(id);
      });
    }, delayMs),
  );
}

const viewTimers = new Map<Tab, ReturnType<typeof setTimeout>>();

/** 보던 쪽을 잠깐 모았다가 적는다(스크롤이 이어지는 동안은 적지 않는다). */
function rememberView(tab: Tab, page: number, pages: number): void {
  if (isUntitled(tab) || page < 1 || pages < 1) return;
  const old = viewTimers.get(tab);
  if (old !== undefined) clearTimeout(old);
  const id = tab.record.id;
  viewTimers.set(
    tab,
    setTimeout(() => {
      viewTimers.delete(tab);
      void invoke('home_view_set', { id, page, pages }).catch(() => {});
    }, 700),
  );
}

/** 탭이 닫힐 때: 기다리던 일을 접고, 보던 쪽만 마지막으로 적는다. */
function dropHomeWork(tab: Tab): void {
  const timer = firstPageTimers.get(tab);
  if (timer !== undefined) clearTimeout(timer);
  firstPageTimers.delete(tab);
  const view = viewTimers.get(tab);
  if (view !== undefined) {
    clearTimeout(view);
    viewTimers.delete(tab);
    const pos = viewOf(tab);
    if (pos && !isUntitled(tab)) void invoke('home_view_set', { id: tab.record.id, page: pos.page, pages: pos.pages }).catch(() => {});
  }
}

function viewOf(tab: Tab): { page: number; pages: number } | null {
  const editor = tab.editor;
  if (editor instanceof OfficeEditor) {
    const pos = editor.position;
    return pos ? { page: pos.part, pages: pos.parts } : null;
  }
  if (editor instanceof PdfEditor && editor.pageCount) return { page: editor.visiblePage, pages: editor.pageCount };
  return null;
}

// ── 예비 HWP 편집기 ─────────────────────────────
// studio 부팅(iframe·27MB wasm 컴파일·글꼴)이 문서 열기 시간의 큰 몫이다. 보이지 않는
// 탭 자리에 하나를 미리 부팅해 두고, HWP 문서를 열면 그 편집기에 바로 싣는다.
let spareHwp: HwpEditor | null = null;
/** 다시 여는 암호 문서. 탭의 암호를 새 편집기에 잇는다(메모리에만). */
let reopening: { path: string; unlock: Unlock } | null = null;
let spareTimer: ReturnType<typeof setTimeout> | null = null;

function takeSpareHwp(): HwpEditor {
  const editor = spareHwp ?? new HwpEditor();
  spareHwp = null;
  return editor;
}

/** 조금 쉬었다가(방금 연 문서의 첫 렌더를 먼저) 예비 편집기를 하나 부팅한다. */
function warmSpareHwp(delayMs = 1500): void {
  if (spareHwp || spareTimer !== null) return;
  spareTimer = setTimeout(() => {
    spareTimer = null;
    if (!spareHwp) void bootSpareHwp().boot();
  }, delayMs);
}

function bootSpareHwp(): HwpEditor {
  if (!spareHwp) {
    spareHwp = new HwpEditor();
    tabs.stage(spareHwp);
  }
  return spareHwp;
}

/** 문서와 상관없는 studio 물음(도구 목록)에 쓸 studio. */
async function toolStudio(): Promise<StudioInstance | null> {
  for (const tab of tabs.list()) {
    const studio = hwpOf(tab)?.studioInstance;
    if (studio) return studio;
  }
  return bootSpareHwp().boot();
}

/** studio(host-shortcut-v1)에서 온 단축키 → 메뉴 항목과 같은 처리기. */
async function handleHostShortcut(commandId: string, tab: Tab): Promise<void> {
  if (history.isViewing && commandId !== 'file:open' && commandId !== 'file:close') return;
  switch (commandId) {
    case 'file:save':
      await saveTab(tab);
      break;
    case 'file:save-as':
      await saveTabAs(tab);
      break;
    case 'file:open':
      await pickAndOpen();
      break;
    case 'file:close':
      await closeTab(tab);
      break;
    case 'file:print':
      await printTab(tab, 'print');
      break;
    default:
      break;
  }
}

async function pickAndOpen(): Promise<void> {
  try {
    const paths = await pickOpen();
    for (const path of paths) await openPath(path);
  } catch (e) {
    notice(errorText(e));
  }
}

// ── 저장 ───────────────────────────────────────
/** 암호 문서의 쓰기는 탭마다 하나다(암호 창이 떠 있는 동안의 저장은 그것에 합친다). */
const sealedWrites = new WeakMap<Tab, Promise<void>>();

function oneWrite(tab: Tab, write: () => Promise<void>): Promise<void> {
  if (!hwpOf(tab)?.sealed) return write();
  const running = write().finally(() => sealedWrites.delete(tab));
  sealedWrites.set(tab, running);
  return running;
}

/** 원본 경로에 쓴다(실패는 던진다). */
async function writeTab(tab: Tab, source: 'save' | 'ai' | 'restore'): Promise<void> {
  const running = sealedWrites.get(tab);
  if (running) return running;
  // 엔진이 멈춘 탭은 바뀜이 없어 보인다 — 저장한 것으로 답하지 않는다.
  if (tab.editor instanceof OfficeEditor && tab.editor.engineLost) await tab.editor.exportBytes();
  // 바뀐 것이 없는 Office 문서는 다시 쓰지 않는다 — LibreOffice가 다시 적으면 원본과 달라진다.
  // PDF도 같다(버전 이력에 같은 내용이 쌓이지 않게).
  if ((tab.editor instanceof OfficeEditor || tab.editor instanceof PdfEditor) && !tab.editor.isDirty()) return;
  await oneWrite(tab, () =>
    keepingDraft(tab, async () => {
      const bytes = await tab.editor.exportBytes(undefined, { interactive: source !== 'ai' });
      await saveDoc(tab.record.id, bytes, source);
      void tellOriginal(tab);
      void history.refresh();
      await tab.editor.markSaved(bytes);
    }),
  );
  onDirtyChanged();
  scheduleFirstPage(tab, 400);
}

/** 저장하는 동안에는 임시 보관본을 뜨지 않고, 저장되면 지운다. */
async function keepingDraft(tab: Tab, work: () => Promise<void>): Promise<void> {
  const done = await recovery.saving(tab);
  let saved = false;
  try {
    await work();
    saved = true;
  } finally {
    await done(saved);
  }
}

/**
 * 계열을 건너는 다른 이름으로 저장: 바꾼 파일을 쓰고 새 탭에 연다. 옮기지 못한 것이 있으므로
 * 저장하지 않은 내용이 있는 원래 탭은 닫지 않는다.
 */
async function openConverted(tab: Tab, path: string, bytes: Uint8Array): Promise<Tab> {
  const dirty = tab.editor instanceof HwpEditor ? await tab.editor.isDirtyNow() : tab.editor.isDirty();
  await exportWrite(path, bytes);
  const opened = await openPath(path);
  if (!opened) throw new Error('converted-not-opened');
  if (!dirty) removeTab(tab);
  return opened;
}

/** target에 새로 쓰고 탭이 그 파일을 가리키게 한다(실패는 던진다). */
async function writeTabTo(tab: Tab, target: string, source: 'save' | 'ai' = 'save'): Promise<void> {
  const hwp = hwpOf(tab);
  // 계열을 건너는 형식은 편집기가 쓰지 못한다(openConverted가 맡는다).
  if (isCross(tab.record.kind, extensionOf(target))) throw new Error('format-mismatch');
  // 다른 저장이 끝나지 않았다. 새 경로의 쓰기는 거기에 합칠 수 없다.
  if (sealedWrites.has(tab)) throw new SaveCancelled();
  await oneWrite(tab, () => keepingDraft(tab, async () => {
    const bytes = await tab.editor.exportBytes(target, { interactive: source !== 'ai', saveAs: true });
    const updated = isUntitled(tab)
      ? await saveDocNew(target, bytes, source)
      : await saveDocAs(tab.record.id, target, bytes, source);
    hwp?.setFormatFor(updated.name);
    tabs.setRecord(tab, updated);
    void tellOriginal(tab);
    void history.refresh();
    await tab.editor.markSaved(bytes);
  }));
  onDirtyChanged();
  scheduleFirstPage(tab, 400);
}

function noticeSaveFailure(e: unknown): void {
  if (e instanceof SaveCancelled) return;
  if (e instanceof Error && e.message === 'unsupported') {
    notice(t('이 형식은 곧 지원할 예정입니다'));
  } else if (e instanceof Error && e.message === 'format-mismatch') {
    notice(t('열 때와 같은 형식으로만 저장할 수 있습니다'));
  } else if (e === 'read_only' || e === 'in_use' || e === 'write_denied' || e === 'disk_full') {
    notice(errorText(e));
  } else {
    notice(t('저장하지 못했습니다'));
  }
}

// ── 밖에서 바뀐 파일 ────────────────────────────
// 저장소는 연 뒤 바뀐 파일을 덮어쓰지 않고 코드로 거절한다. 어떻게 할지는 사람이 고른다.
const OUTSIDE: Record<string, { title: string; agent: string }> = {
  changed: {
    title: '다른 곳에서 파일이 바뀌었습니다',
    agent: 'the file changed on disk after it was opened',
  },
  gone: {
    title: '파일이 옮겨졌거나 삭제되었습니다',
    agent: 'the file was moved or deleted',
  },
  unavailable: {
    title: '파일이 있던 폴더나 저장 장치를 찾을 수 없습니다',
    agent: 'the folder or drive of the file cannot be reached',
  },
  original_not_kept: {
    title: '받은 원본을 보관하지 못해 저장하지 않았습니다',
    agent: 'the received original of the file could not be kept',
  },
};
let askingOutside = false;

/** 저장이 거절됐을 때 묻는다. 다른 이름으로 저장했으면 true. */
async function askOutside(tab: Tab, code: string): Promise<boolean> {
  if (askingOutside) return false;
  askingOutside = true;
  const buttons = [t('다른 이름으로 저장…'), ...(code === 'changed' ? [t('바뀐 파일 다시 열기')] : []), t('취소')];
  const choice = await confirmDialog({
    title: t(OUTSIDE[code].title),
    message: `${tab.record.name}\n\n${t('파일에는 아무것도 쓰지 않았습니다. 바꾼 내용은 화면에 남아 있습니다.')}`,
    buttons,
  });
  askingOutside = false;
  if (choice === 0) return saveTabAs(tab);
  if (code === 'changed' && choice === 1) await reopenChanged(tab);
  return false;
}

/** 내 내용을 버전에 남기고 디스크의 파일을 다시 연다. */
async function reopenChanged(tab: Tab): Promise<void> {
  const path = tab.record.path;
  try {
    const bytes = await unsavedBytes(tab);
    if (bytes) await keepDoc(tab.record.id, bytes);
  } catch {
    notice(t('바꾼 내용을 남기지 못해 다시 열지 않았습니다'));
    return;
  }
  removeTab(tab);
  await openPath(path, undefined, false);
}

/** 창을 다시 볼 때 열린 파일을 확인한다. 같은 일은 한 번만 알린다. */
const toldOutside = new WeakMap<Tab, string>();
async function checkOutside(): Promise<void> {
  for (const tab of [...tabs.list()]) {
    if (askingOutside || document.querySelector('.dialog-backdrop')) return;
    if (isUntitled(tab) || !tabs.list().includes(tab)) continue;
    const code = await checkDoc(tab.record.id).then(() => '', String);
    if (!(code in OUTSIDE)) {
      toldOutside.delete(tab);
      continue;
    }
    if (toldOutside.get(tab) === code) continue;
    toldOutside.set(tab, code);
    if (code !== 'changed') {
      notice(`${tab.record.name}: ${t(OUTSIDE[code].title)}`);
      continue;
    }
    askingOutside = true;
    const choice = await confirmDialog({
      title: t(OUTSIDE[code].title),
      message: tab.record.name,
      buttons: [t('바뀐 파일 다시 열기'), t('나중에')],
    });
    askingOutside = false;
    if (choice === 0) await reopenChanged(tab);
  }
}

/** 바깥 에이전트의 저장: 묻지 않고 까닭을 돌려준다. 덮어쓰는 길은 없다. */
function failForAgent(e: unknown): never {
  if (e instanceof SaveCancelled) {
    throw new Error('Not saved: the user has not finished saving this document. Nothing was written.');
  }
  const outside = OUTSIDE[String(e)];
  if (!outside) throw e;
  throw new Error(
    `Not saved: ${outside.agent}. Nothing was written. Use save_as with a different path, or ask the user what to do.`,
  );
}

async function saveTab(tab: Tab): Promise<boolean> {
  if (isUntitled(tab)) return linkOf(tab.docId) ? saveLinked(tab) : saveTabAs(tab);
  // 옛 형식의 원본에는 쓰지 않는다. 새 형식의 새 파일로 저장한다.
  if (modernOf(tab.record.kind) && tab.editor.isDirty()) return saveTabAs(tab);
  try {
    const pdf = tab.editor instanceof PdfEditor ? tab.editor : null;
    if (pdf?.isDirty() && (await pdf.breaksSignature())) return await askSigned(tab, pdf);
    const office = tab.editor instanceof OfficeEditor ? tab.editor : null;
    if (office?.isDirty() && office.savingLosesDiagrams) return await askDiagrams(tab, office);
    await writeTab(tab, 'save');
    return true;
  } catch (e) {
    if (String(e) in OUTSIDE) return askOutside(tab, String(e));
    noticeSaveFailure(e);
    return false;
  }
}

// ── 전자 서명이 든 PDF ──────────────────────────
// 다시 쓰면 서명이 더는 유효하지 않으므로, 처음 덮어쓰기 전에 사람이 고른다.
const samePath = (a: string, b: string): boolean => a.toLowerCase() === b.toLowerCase();

let askingSigned = false;
async function askSigned(tab: Tab, editor: PdfEditor): Promise<boolean> {
  if (askingSigned) return false; // 저장 단축키를 연달아 눌러도 창은 하나
  askingSigned = true;
  const choice = await confirmDialog({
    title: t('전자 서명이 있는 PDF입니다'),
    message: `${tab.record.name}\n\n${t('이대로 저장하면 파일을 다시 쓰게 되어 전자 서명이 더는 유효하지 않게 됩니다. 사본에 저장하면 원본의 서명은 그대로 남습니다.')}`,
    buttons: [t('사본 저장…'), t('그대로 저장'), t('취소')],
  });
  askingSigned = false;
  if (choice === 1) {
    editor.acceptSignatureLoss();
    return saveTab(tab);
  }
  if (choice !== 0) return false;
  const base = tab.record.name.replace(/\.pdf$/i, '');
  const target = await pickSavePath(`${base} (${t('사본')}).pdf`, folderOf(tab.record.path));
  if (!target) return false;
  if (samePath(target, tab.record.path)) {
    notice(t('원본과 다른 이름을 고르세요'));
    return false;
  }
  await writeTabTo(tab, target);
  editor.acceptSignatureLoss();
  return true;
}

// ── 되살린 슬라이드의 다이어그램 ─────────────────
let askingDiagrams = false;
/** ODP 보관본에서 되살린 내용을 원본에 쓰기 전에 사람이 고른다. */
async function askDiagrams(tab: Tab, editor: OfficeEditor): Promise<boolean> {
  if (askingDiagrams) return false;
  askingDiagrams = true;
  const choice = await confirmDialog({
    title: t('원본의 다이어그램이 도형으로 바뀝니다'),
    message: `${tab.record.name}\n\n${t('되살린 내용을 원본에 저장하면 다이어그램은 도형 묶음이 되고, 테마 글꼴과 쓰지 않는 레이아웃도 달라질 수 있습니다. 다른 이름으로 저장하면 원본은 그대로 남습니다.')}`,
    buttons: [t('다른 이름으로 저장…'), t('덮어쓰기'), t('취소')],
  });
  askingDiagrams = false;
  if (choice === 1) {
    editor.acceptDiagramLoss();
    return saveTab(tab);
  }
  return choice === 0 ? saveTabAs(tab) : false;
}

/** 바깥 에이전트는 서명을 깨거나 다이어그램을 잃는 덮어쓰기를 하지 않는다. */
async function refuseSignedOverwrite(tab: Tab): Promise<void> {
  const modern = modernOf(tab.record.kind);
  if (modern && tab.editor.isDirty()) {
    throw new Error(
      `Not saved: DoorWest does not write the old .${tab.record.kind} format. Nothing was written and the original is unchanged. Use save_as with a .${modern} path.`,
    );
  }
  if (tab.editor instanceof OfficeEditor && tab.editor.isDirty() && tab.editor.savingLosesDiagrams) {
    throw new Error(
      'Not saved: this deck was restored from a recovery copy and saving over the original would turn its diagrams into plain shapes. Nothing was written. Use save_as with a different path, or ask the user to save it.',
    );
  }
  if (tab.editor instanceof PdfEditor && tab.editor.isDirty() && (await tab.editor.breaksSignature())) {
    throw new Error(
      'Not saved: this PDF carries a digital signature that rewriting it would invalidate. Nothing was written. Use save_as with a different path, or ask the user to save it.',
    );
  }
}

async function saveActiveTab(): Promise<boolean> {
  const tab = tabs.active();
  return tab ? saveTab(tab) : false;
}

async function saveTabAs(tab: Tab): Promise<boolean> {
  if (askingPassword()) return false;
  try {
    const picked = await pickSaveAs(tab, tabs);
    if (!picked) return false;
    const { path: target, converted } = picked;
    if (converted) {
      await openConverted(tab, target, converted);
      return true;
    }
    const pdf = tab.editor instanceof PdfEditor ? tab.editor : null;
    if (pdf && samePath(target, tab.record.path)) return saveTab(tab);
    if (tab.editor instanceof OfficeEditor && tab.editor.savingLosesDiagrams && samePath(target, tab.record.path)) {
      return saveTab(tab);
    }
    const breaks = (await pdf?.breaksSignature()) ?? false;
    await writeTabTo(tab, target);
    if (pdf && breaks) {
      pdf.acceptSignatureLoss();
      notice(t('새 파일의 전자 서명은 유효하지 않습니다. 원본은 그대로입니다'));
    }
    return true;
  } catch (e) {
    if (String(e) in OUTSIDE) return askOutside(tab, String(e));
    noticeSaveFailure(e);
    return false;
  }
}

// ── 인쇄·PDF ────────────────────────────────────
let printing = false;


/** 다 열리지 않은 HWP는 내보낼 쪽이 없다. 쓰기 실패로 알리지 않고 까닭을 알린다. */
function stillOpening(tab: Tab): boolean {
  if (!hwpOf(tab)?.opening) return false;
  notice(t('문서가 다 열린 뒤에 다시 해 주세요'));
  return true;
}

/** 인쇄(macOS 인쇄 창) 또는 PDF로 내보내기(저장 위치를 묻고 바로 쓴다). */
async function printTab(tab: Tab, mode: PrintMode): Promise<void> {
  const hwp = hwpOf(tab);
  const office = tab.editor instanceof OfficeEditor ? tab.editor : null;
  if (tab.editor instanceof PdfEditor) {
    await printPdf(tab, tab.editor, mode);
    return;
  }
  if (!hwp && !office) {
    notice(t('이 형식은 곧 지원할 예정입니다'));
    return;
  }
  if (stillOpening(tab)) return;
  if (printing) return;
  printing = true;
  try {
    let pdfPath: string | undefined;
    if (mode === 'pdf') {
      if (!(await confirmUnlocked(tab, 'pdf'))) return;
      const base = tab.record.name.replace(/\.[^.]+$/, '') || tab.record.name;
      const picked = await pickPdfPath(`${base}.pdf`, folderOf(tab.record.path));
      if (!picked) return;
      pdfPath = picked;
    }
    let done = true;
    if (hwp) done = await printDocument(hwp, mode, pdfPath);
    else if (mode === 'pdf') await office!.exportPdf(pdfPath!);
    else done = await office!.print();
    // Windows의 PrintToPdf는 쓰지 못해도 오류 없이 false만 준다.
    if (mode === 'pdf') notice(done ? t('PDF로 저장했습니다') : t('PDF로 저장하지 못했습니다. 보안 프로그램이 쓰기를 막았을 수 있습니다'));
  } catch {
    notice(mode === 'pdf' ? t('PDF로 저장하지 못했습니다. 보안 프로그램이 쓰기를 막았을 수 있습니다') : t('인쇄하지 못했습니다'));
  } finally {
    printing = false;
  }
}

/** PDF 탭: 지금 고친 것까지 담아 인쇄하거나, 'pdf'면 사본으로 쓴다(탭은 원본을 그대로 가리킨다). */
async function printPdf(tab: Tab, editor: PdfEditor, mode: PrintMode): Promise<void> {
  if (printing) return;
  printing = true;
  try {
    if (mode === 'pdf') {
      const base = tab.record.name.replace(/\.[^.]+$/, '') || tab.record.name;
      const target = await pickPdfPath(`${base}.pdf`, folderOf(tab.record.path));
      if (!target) return;
      // 열려 있는 원본이면 저장이다.
      let breaks = false;
      if (samePath(target, tab.record.path)) {
        if (!(await saveTab(tab))) return;
      } else {
        breaks = await editor.breaksSignature();
        await saveDocNew(target, await editor.exportBytes(), 'save');
      }
      notice(breaks ? t('새 파일의 전자 서명은 유효하지 않습니다. 원본은 그대로입니다') : t('PDF로 저장했습니다'));
      return;
    }
    await printPdfBytes(await editor.printBytes());
  } catch {
    notice(mode === 'pdf' ? t('PDF로 저장하지 못했습니다. 보안 프로그램이 쓰기를 막았을 수 있습니다') : t('인쇄하지 못했습니다'));
  } finally {
    printing = false;
  }
}

function onDirtyChanged(): void {
  tabs.sync();
  for (const area of commandAreas) area.refresh();
  const tab = tabs.active();
  titlebar.setDoc(tab?.record ?? null, tab?.editor.isDirty() ?? false);
  void setUnsaved(tabs.anyDirty()).catch(() => {});
}

// ── 닫기(탭·창) ────────────────────────────────
/** 편집기에 직접 물은 바뀜. HWP의 알림은 조금 늦게 와, 지우기 전에는 이것을 본다. */
async function isDirtyNow(tab: Tab): Promise<boolean> {
  const hwp = hwpOf(tab);
  return hwp ? hwp.isDirtyNow().catch(() => hwp.isDirty()) : tab.editor.isDirty();
}

/** 창을 닫기 전에 보관본 지우기를 기다리는 한도. 답 없는 디스크가 창을 붙들지 않게 한다. */
const CLOSE_WAIT_MS = 3000;
async function closeTab(tab: Tab): Promise<void> {
  // 암호 창이 떠 있으면 저장이 끝나지 않았다. 그 창에 먼저 답한다.
  if (askingPassword()) return;
  const dirty = await isDirtyNow(tab);
  if (!tabs.list().includes(tab)) return;
  if (dirty) {
    const choice = await confirmDialog({
      title: t('저장하지 않은 변경이 있습니다'),
      message: tab.record.name,
      buttons: [t('저장'), t('저장 안 함'), t('취소')],
    });
    if (choice === 2) return;
    // 저장하는 동안 고친 것이 있으면 닫지 않는다.
    if (choice === 0 && (!(await saveTab(tab)) || (await isDirtyNow(tab)))) return;
  }
  removeTab(tab);
}

function removeTab(tab: Tab): void {
  // 편집기를 없애기 전에 부른다(멈춘 엔진의 보관본은 남긴다).
  void recovery.close(tab);
  dropHomeWork(tab);
  forgetLink(tab.docId);
  tabs.remove(tab);
  onDirtyChanged();
}

let closingWindow = false;
/** 창 닫기와 종료, 새 버전 설치가 함께 부른다. 묻는 동안 다시 와도 확인 창은 하나다. */
async function closeWindowConfirm(then: () => Promise<void> = forceCloseWindow): Promise<void> {
  if (closingWindow || askingPassword()) return;
  closingWindow = true;
  try {
    await confirmAndClose(then);
  } finally {
    closingWindow = false;
  }
}

async function confirmAndClose(then: () => Promise<void>): Promise<void> {
  const flags = await Promise.all(tabs.list().map(isDirtyNow));
  const dirty = tabs.list().filter((_, i) => flags[i]);
  // 여기까지 오면 저장했거나 저장 안 함을 고른 것이다. 지운 뒤에 창을 닫는다.
  const closeAll = async (): Promise<void> => {
    const removed = Promise.all(tabs.list().map((tab) => recovery.close(tab))).catch(() => {});
    await Promise.race([removed, new Promise((resolve) => setTimeout(resolve, CLOSE_WAIT_MS))]);
    await then();
  };
  if (dirty.length === 0) {
    await closeAll();
    return;
  }
  const choice = await confirmDialog({
    title: t('저장하지 않은 변경이 있습니다'),
    message: dirty.map((tab) => tab.record.name).join('\n'),
    buttons: [t('저장'), t('저장 안 함'), t('취소')],
  });
  if (choice === 2) return;
  if (choice === 0) {
    for (const tab of dirty) {
      // 저장 실패, 또는 저장하는 동안 고친 것이 있으면 창을 닫지 않는다.
      if (!(await saveTab(tab)) || (await isDirtyNow(tab))) return;
    }
  }
  await closeAll();
}

// ── 메뉴·네이티브 이벤트 ───────────────────────
/** 삽입·서식 메뉴 id → 명령 표에서 studio 실행으로 옮긴다. */
function runMenuCommand(id: string, tab: Tab): boolean {
  if (tab.editor instanceof OfficeEditor) {
    if (id !== 'insert-table') return tab.editor.run(id);
    officeCommands.openTablePanel();
    return true;
  }
  const hwp = hwpOf(tab);
  if (!hwp) return false;
  const cmd = [...HWP_TOOLBOX, ...HWP_FORMAT_TOGGLES, ...HWP_FORMAT_VALUES].find((c) => c.id === id);
  if (!cmd?.studioId) return false;
  hwp.runCommand(cmd.studioId, cmd.params, cmd.allowDialog ?? false);
  return true;
}

const VIEWING_MENUS = new Set([
  'app:versions',
  'app:new',
  'app:open',
  'app:close-tab',
  'toggle-ai',
  'connect-agents',
  'settings',
  'licenses',
  'about',
]);

async function onMenu(id: string): Promise<void> {
  // AI 패널 입력 칸에서의 ⌘Z·⌘⇧Z는 문서가 아니라 적던 글을 되돌린다.
  if ((id === 'undo' || id === 'redo') && document.activeElement?.closest('#ai-panel')) {
    document.execCommand(id);
    return;
  }
  // 지난 버전을 보는 동안에는 가려진 지금 문서를 고치거나 저장하지 않는다.
  if (history.isViewing && !VIEWING_MENUS.has(id)) return;
  aiPanel.releaseFocus();
  const tab = tabs.active();
  switch (id) {
    case 'app:save':
      if (tab) await saveTab(tab);
      break;
    case 'app:save-as':
      if (tab) await saveTabAs(tab);
      break;
    case 'app:versions':
      history.open();
      break;
    case 'app:new':
      await newDocument();
      break;
    case 'app:open':
      await pickAndOpen();
      break;
    case 'app:close-tab':
      if (tab) await closeTab(tab);
      break;
    case 'app:print':
      if (tab) await printTab(tab, 'print');
      break;
    case 'app:export':
      // PDF 문서의 내보내기는 고친 것을 담은 PDF 사본이다.
      if (tab?.editor instanceof PdfEditor) await printTab(tab, 'pdf');
      else if (tab && !stillOpening(tab)) await runExport(tab, tabs);
      break;
    case 'app:export-pdf':
      if (tab) await printTab(tab, 'pdf');
      break;
    case 'app:google-open':
      await openGoogle();
      break;
    case 'app:google-sign-out':
      await signOutGoogle();
      break;
    case 'app:google-upload':
      if (tab) await uploadTab(tab);
      break;
    case 'undo':
      tab?.editor.undo();
      break;
    case 'redo':
      tab?.editor.redo();
      break;
    case 'find':
      tab?.editor.exec('find');
      break;
    case 'zoom-in':
    case 'zoom-out':
    case 'zoom-actual':
    case 'zoom-fit':
      if (tab) {
        tab.editor.exec(id);
        // 확대/축소는 더티를 만들지 않아 onDirty가 안 오므로 막대를 직접 다시 읽는다.
        window.setTimeout(() => void statusbar.refresh(), 400);
      }
      break;
    case 'size-up':
    case 'size-down':
      if (tab) tab.editor.exec(id);
      break;
    case 'toggle-side': {
      const el = document.getElementById('side') as HTMLElement;
      el.hidden = !el.hidden;
      break;
    }
    case 'toggle-thumbs': {
      const el = document.getElementById('thumbs-host') as HTMLElement;
      el.hidden = !el.hidden;
      break;
    }
    case 'connect-agents':
      await openAgentsDialog();
      break;
    case 'settings':
      await openGlmSettings(undefined, () => void openLocalSettings((added) => void aiPanel.localChanged(added)));
      break;
    case 'licenses':
      await showLicenses();
      break;
    case 'about':
      await openAbout(() => void showLicenses());
      break;
    case 'toggle-ai':
      aiPanel.toggle();
      break;
    default: {
      // studio에만 있는 메뉴 항목. 사용자가 직접 고른 것이라 대화상자를 여는 명령도 허용한다.
      const studio = parseStudioId(id);
      if (studio) hwpOf(tab)?.runCommand(studio.command, studio.params, true);
      // 삽입·서식 메뉴는 명령 표 하나로 실행한다. 아직 화면이 없는 항목은
      // 조용히 둔다.
      else if (tab) runMenuCommand(id, tab);
      break;
    }
  }
  // 맥은 체크 항목을 누르면 표시가 저 혼자 뒤집히므로 내용이 같아도 다시 그린다.
  systemMenu?.forget();
  refreshMenu();
}

async function showLicenses(): Promise<void> {
  try {
    textDialog(t('오픈소스 라이선스'), await invoke<string>('licenses_text'));
  } catch {
    notice(t('라이선스 문서를 읽지 못했습니다'));
  }
}

function handleOpenPaths(paths: string[]): void {
  void (async () => {
    for (const path of paths) await openPath(path);
  })();
}

// ── 시작 ───────────────────────────────────────
const home = new Home(homeEl, {
  open: (path) => void openPath(path),
  pickAndOpen: () => void pickAndOpen(),
  openGoogle: () => void openGoogle(),
  create: (kind) => void newDocument(kind),
  resume: (record, facts, withChat) => void resumeDocument(record, facts, withChat),
  ask: (text, files) => aiPanel.ask(text, files),
  startTemplate,
  useOwnTemplate: () => void useOwnTemplate(),
  agentName: () => aiPanel.choiceName,
  agentId: () => aiPanel.choiceId,
  agentProfile: () => aiPanel.choiceProfile,
  openAgentSettings: () => void openAgentsDialog(),
  recovery: () => recovery.banner(),
});

const recovery = new Recovery({
  tabs: () => tabs.list(),
  openOriginal: async (path, bytes) => {
    try {
      const record = await openDocByPath(path);
      // 읽어 두어야 저장할 때 밖에서 바뀐 것을 안다.
      const disk = new Uint8Array(await readDoc(record.id));
      const tab = await openRecord(record, bytes);
      if (tab?.editor instanceof OfficeEditor) tab.editor.noteOriginal(disk);
      return tab;
    } catch (e) {
      notice(errorText(e));
      return null;
    }
  },
  openUnsaved: (name, kind, id, bytes) =>
    openRecord(
      {
        id: `untitled-recovered-${id}`,
        path: '',
        name,
        kind: kind as DocRecord['kind'],
        openedAt: Date.now(),
        savedAt: null,
      },
      bytes,
    ),
  removeTab,
  isDirty: isDirtyNow,
  dropTab: (tab) => {
    dropHomeWork(tab);
    tabs.remove(tab);
    onDirtyChanged();
  },
  changed: () => home.redraw(),
});

void checkGoogle().then((ready) => {
  if (!ready) return;
  home.redraw();
  systemMenu?.request();
});

appEl.classList.add('is-home');

/** 홈의 "이어서 열기": 열고 보던 쪽으로 간다. 대화도 함께면 AI 패널을 그 대화로 연다. */
async function resumeDocument(record: HomeRecord, facts: HomeFacts | null, withChat: boolean): Promise<void> {
  const tab = await openPath(record.path);
  if (!tab) return;
  if (withChat && facts?.session) aiPanel.openResumed(facts.session.agent, facts.session.profile);
  const page = facts?.page;
  if (!page) return;
  // 편집기가 막 떴을 때는 쪽 이동이 먼저 지나갈 수 있어 한 번 더 확인한다.
  const go = async (): Promise<boolean> => {
    const editor = tab.editor;
    if (editor instanceof HwpEditor) return editor.gotoPage(page);
    if (editor instanceof PdfEditor) {
      editor.gotoPage(page);
      return true;
    }
    if (editor instanceof OfficeEditor) {
      await editor.showPart(page - 1);
      return true;
    }
    return true;
  };
  if (!(await go())) window.setTimeout(() => void go(), 600);
}
maskHooks.open = (path) => openPath(path);
tabs.onCloseClick = (tab) => void closeTab(tab);
tabs.onRecord = (tab) => void bindMail(tab.docId, tab.record.path).catch(() => {});
tabs.onChange = () => {
  aiPanel.tabChanged();
  syncShell();
  focusOffice();
};
newTabBtn.addEventListener('click', () => tabs.showHome());

void (async () => {
  await listen<{ id: string }>('menu', ({ payload }) => void onMenu(payload.id));
  // 탭이 바뀌기 전에는 syncShell이 돌지 않으므로, 홈의 메뉴는 여기서 채운다.
  titlebar.setMenu(menuKind(tabs.active()), () => readMenus(tabs.active()));
  refreshMenu();
  await listen<string[]>('open-paths', ({ payload }) => handleOpenPaths(payload));
  await listen<{ paths: string[]; x: number; y: number }>('files-dropped', ({ payload }) => {
    if (!aiPanel.acceptDrop(payload.paths, payload.x, payload.y)) handleOpenPaths(payload.paths);
  });
  // ⌘K: 홈의 문서 이름 찾기.
  document.addEventListener('keydown', (e) => {
    if ((isWindows ? e.ctrlKey && !e.metaKey : e.metaKey && !e.ctrlKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'k' && titlebar.focusHomeSearch()) {
      e.preventDefault();
    }
  });
  await listen('close-request', () => void closeWindowConfirm());
  await listen('tauri://focus', () => void checkOutside());
  // 임시 보관을 시작한다. 남은 보관본 읽기는 파일 열기와 MCP를 막지 않는다.
  recovery.start();
  // 내장 MCP 서버의 도구 호출(바깥 에이전트).
  await startMcpBridge({
    tabs,
    template: templateOf,
    openPath: (path, report) => openPath(path, report, false),
    newDocument,
    save: async (tab) => {
      await refuseSignedOverwrite(tab);
      await writeTab(tab, 'ai').catch(failForAgent);
    },
    saveAs: async (tab, path) => {
      if (samePath(path, tab.record.path)) await refuseSignedOverwrite(tab);
      await writeTabTo(tab, path, 'ai').catch(failForAgent);
    },
    openConverted: (tab, path, bytes) => openConverted(tab, path, bytes),
    close: removeTab,
    toolStudio,
    currentRequest: () => aiPanel.currentRequest(),
    beforeWrite: (tab, request) => aiPanel.beforeWrite(tab, request),
  }).catch((e) => console.error('DW mcp bridge failed', e));
  // 웹뷰가 뜨기 전에 도착한 열기 요청(Finder 두 번 클릭 등)을 몰아 받는다.
  const pending = await pendingOpenPaths().catch(() => [] as string[]);
  handleOpenPaths(pending);
  // 열 문서가 없으면 첫 HWP 문서를 빨리 열도록 예비 편집기를 바로 부팅한다.
  if (pending.length === 0) warmSpareHwp(300);
  // 예비 HWP 부팅 뒤에 최근 사용한 Office 모듈만 올린다.
  if (warmFormats(pending).length === 0) {
    setTimeout(async () => {
      try {
        const recent = await recentList();
        const formats = warmFormats(recent.map((record) => record.kind));
        if (formats.length) await invoke('office_warm', { formats });
      } catch (error) {
        console.debug('DW office warm failed', error);
      }
    }, 2000);
  }
  startUpdates(closeWindowConfirm);
  // 첫 화면이 홈이면 최근 문서로 바로 그린다(열 문서가 대기 중이면 그 탭이 앞에 온다).
  if (tabs.active() === null) void home.show();
})();

// 언어 판별 결과를 확인 로그로 남긴다(스모크 시험에서 본다).
console.debug(`DW ui boot lang=${currentLang()}`);
