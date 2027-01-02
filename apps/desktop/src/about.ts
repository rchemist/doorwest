// 앱 소개 창(앱 메뉴 "도어웨스트에 관하여"). 홈 화면과 같은 모양.
// 번들 정보는 Rust(home.rs about_info), 바깥 링크는 허용한 주소만 기본 앱으로 연다(open_link).
import { invoke } from '@tauri-apps/api/core';

import { notice } from './dialog';
import { t, tx } from './i18n';
import { svg } from './icons';
import { isWindows } from './platform';
import { checkUpdates, setUpdatesOn, updatesOn } from './update';

interface AboutInfo {
  version: string;
  build: string | null;
}

const WEBSITE = 'https://rchemist.io/doorwest';
const PRIVACY = 'https://rchemist.io/doorwest/privacy';
const MAIL = 'mailto:service@rchemist.io';

let shown = false;

const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls = '', text?: string): HTMLElementTagNameMap[K] => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text !== undefined) node.textContent = text;
  return node;
};

/** "버전 0.3.0" — 빌드 번호가 버전과 다를 때만 "(빌드 N)"을 붙인다. */
export function versionLine(info: AboutInfo): string {
  const base = tx('버전 {v}', { v: info.version });
  return info.build && info.build !== info.version ? `${base} ${tx('(빌드 {b})', { b: info.build })}` : base;
}

export async function openAbout(onLicenses: () => void): Promise<void> {
  if (shown) return;
  shown = true;
  const info = await invoke<AboutInfo>('about_info').catch(() => ({ version: '', build: null }) as AboutInfo);

  const backdrop = el('div', 'dialog-backdrop');
  const box = el('div', 'about');
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-modal', 'true');
  box.setAttribute('aria-label', t('도어웨스트에 관하여'));

  const icon = el('img', 'about-icon');
  icon.src = 'about-icon.png';
  icon.alt = '';
  icon.draggable = false;
  const name = el('h1', 'about-name', t('도어웨스트'));
  const version = el('div', 'about-version', info.version ? versionLine(info) : '');
  const lede = el('p', 'about-lede', t('HWP와 DOCX, XLSX, PPTX, PDF를 한 창에서 열고 고치는 무료 오픈소스 앱입니다.'));

  const link = (iconName: string, label: string, detail: string, url: string): HTMLButtonElement => {
    const b = el('button', 'about-link');
    b.type = 'button';
    b.innerHTML = svg(iconName);
    b.append(el('span', 'about-link-label', label), el('span', 'about-link-detail', detail));
    b.addEventListener('click', () => {
      void invoke('open_link', { url }).catch(() => notice(t('링크를 열지 못했습니다')));
    });
    return b;
  };
  const links = el('div', 'about-links');
  const licenses = el('button', 'about-link');
  licenses.type = 'button';
  licenses.innerHTML = svg('doc');
  licenses.append(el('span', 'about-link-label', t('오픈소스 라이선스')));
  licenses.addEventListener('click', () => {
    close();
    onLicenses();
  });
  const update = el('button', 'about-link');
  update.type = 'button';
  update.innerHTML = svg('redo');
  update.append(el('span', 'about-link-label', t('새 버전 확인')));
  update.addEventListener('click', () => {
    close();
    void checkUpdates(true);
  });
  const auto = el('label', 'about-auto');
  const autoBox = el('input');
  autoBox.type = 'checkbox';
  autoBox.checked = updatesOn();
  autoBox.addEventListener('change', () => setUpdatesOn(autoBox.checked));
  auto.append(autoBox, el('span', '', t('하루에 한 번 확인해 새 버전이 나오면 알려 주기')));
  links.append(
    update,
    auto,
    link('home', t('웹사이트'), 'rchemist.io/doorwest', WEBSITE),
    link('shield', t('개인정보 처리방침'), 'rchemist.io/doorwest/privacy', PRIVACY),
    link('chat', t('문의'), 'service@rchemist.io', MAIL),
    licenses,
  );
  if (isWindows) {
    const defaults = el('button', 'about-link');
    defaults.type = 'button';
    defaults.innerHTML = svg('doc');
    defaults.append(el('span', 'about-link-label', t('Windows 설정에서 기본 앱 고르기')));
    defaults.addEventListener('click', () => {
      void invoke('default_handler_set').catch(() => notice(t('Windows 설정을 열지 못했습니다')));
    });
    links.append(defaults);
  }

  const maker = el('div', 'about-maker');
  maker.append(el('span', '', t('만든 곳')), el('b', '', t('알케미스트 주식회사 (Rchemist Co., Ltd.)')));
  const copy = el('div', 'about-copy', '© 2026 Rchemist Co., Ltd.');
  const closeBtn = el('button', 'btn about-close', t('닫기'));
  closeBtn.type = 'button';

  box.append(icon, name, version, lede, links, maker, copy, closeBtn);
  backdrop.append(box);

  const close = (): void => {
    shown = false;
    backdrop.remove();
    document.removeEventListener('keydown', onKey);
  };
  const onKey = (e: KeyboardEvent): void => {
    if (e.key === 'Escape') close();
  };
  closeBtn.addEventListener('click', close);
  backdrop.addEventListener('click', (e) => {
    if (e.target === backdrop) close();
  });
  document.addEventListener('keydown', onKey);
  document.body.append(backdrop);
  closeBtn.focus();
}
