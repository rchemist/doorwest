// Office(OOXML) 고치기·저장의 공통 도우미. 원본 ZIP을 풀어 두고, 바뀐 파트만 새 바이트로 갈아 끼워
// 다시 묶는다. 손대지 않은 파트는 풀었던 바이트 그대로 다시 넣는다.
// XML은 브라우저의 DOMParser·XMLSerializer로 읽고 쓴다(바뀐 파트만 다시 쓴다).
import { strFromU8, strToU8, unzipSync, zipSync } from 'fflate';
import type { Zippable } from 'fflate';

export const W_NS = 'http://schemas.openxmlformats.org/wordprocessingml/2006/main';
export const S_NS = 'http://schemas.openxmlformats.org/spreadsheetml/2006/main';
export const XML_NS = 'http://www.w3.org/XML/1998/namespace';
export const REL_NS = 'http://schemas.openxmlformats.org/package/2006/relationships';
export const CT_NS = 'http://schemas.openxmlformats.org/package/2006/content-types';

/** 이미 줄어든 형식(그림·글꼴)은 다시 줄이지 않는다. 저장 시간을 아낀다. */
const STORED = /\.(png|jpe?g|gif|bmp|tiff?|emf|wmf|webp|mp3|mp4|m4a|wav|wdp|odttf|ttf|otf|bin)$/i;

export type XmlPart = { doc: XMLDocument; decl: string };

export class Package {
  /** 원본 파트(풀린 바이트). 순서는 원본 ZIP의 순서다. */
  readonly files: Record<string, Uint8Array>;
  /** 바뀐 파트(경로 → 새 바이트). null이면 지운다. */
  private changed = new Map<string, Uint8Array | null>();
  /** 읽어 둔 XML 파트(고치기 대상). 저장할 때 바뀐 것만 다시 쓴다. */
  private xml = new Map<string, XmlPart>();
  private dirtyXml = new Set<string>();

  /** 마지막으로 저장한(처음엔 받은) ZIP 바이트. */
  private last: Uint8Array;

  constructor(bytes: Uint8Array) {
    this.files = unzipSync(bytes);
    this.last = bytes;
  }

  /** 지금 모습의 ZIP 바이트. 바뀐 것이 없으면 마지막 바이트를 그대로 돌려준다(다시 묶지 않는다). */
  bytes(): Uint8Array { return this.build() ?? this.last; }

  has(path: string) { return path in this.files && this.changed.get(path) !== null; }

  text(path: string): string | null {
    const b = this.changed.has(path) ? this.changed.get(path) : this.files[path];
    return b ? strFromU8(b) : null;
  }

  /** XML 파트를 DOM으로 읽는다(한 번만 읽고 기억한다). */
  part(path: string): XmlPart | null {
    const got = this.xml.get(path);
    if (got) return got;
    const src = this.text(path);
    if (src == null) return null;
    const decl = /^﻿?<\?xml[^>]*\?>\s*/.exec(src)?.[0].replace(/^﻿/, '') ?? '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\r\n';
    const doc = new DOMParser().parseFromString(src, 'application/xml');
    if (doc.getElementsByTagName('parsererror').length) return null;
    const p = { doc, decl };
    this.xml.set(path, p);
    return p;
  }

  /** 이 XML 파트를 저장할 때 다시 쓴다. */
  touch(path: string) { this.dirtyXml.add(path); }

  remove(path: string) { this.changed.set(path, null); this.xml.delete(path); this.dirtyXml.delete(path); }

  get dirty() { return this.dirtyXml.size > 0 || this.changed.size > 0; }

  /** 다시 묶은 ZIP. 바뀐 것이 없으면 null(원본을 그대로 쓰면 된다). */
  build(): Uint8Array | null {
    if (!this.dirty) return null;
    for (const path of this.dirtyXml) {
      const p = this.xml.get(path)!;
      this.changed.set(path, strToU8(p.decl + new XMLSerializer().serializeToString(p.doc.documentElement)));
    }
    this.dirtyXml.clear();
    const out: Zippable = {};
    for (const name of Object.keys(this.files)) {
      const b = this.changed.has(name) ? this.changed.get(name) : this.files[name];
      if (b == null) continue;
      // 디렉터리 항목('…/')은 빈 바이트 그대로 둔다.
      out[name] = [b, { level: name.endsWith('/') || STORED.test(name) ? 0 : 6 }];
    }
    for (const [name, b] of this.changed) if (!(name in this.files) && b) out[name] = [b, { level: 6 }];
    // 다음 저장의 기준을 지금 모습으로 옮긴다.
    for (const [name, b] of this.changed) { if (b) this.files[name] = b; else delete this.files[name]; }
    this.changed.clear();
    this.last = zipSync(out);
    return this.last;
  }
}

/** 같은 이름공간의 첫 자식 요소. */
export function child(el: Element, ns: string, local: string): Element | null {
  for (let c = el.firstElementChild; c; c = c.nextElementSibling) if (c.namespaceURI === ns && c.localName === local) return c;
  return null;
}

export function children(el: Element, ns: string, local: string): Element[] {
  const out: Element[] = [];
  for (let c = el.firstElementChild; c; c = c.nextElementSibling) if (c.namespaceURI === ns && c.localName === local) out.push(c);
  return out;
}

/** 대소문자를 가리지 않는 글자 찾기용 정규식(찾기 막대와 같은 규칙). */
export const findRe = (q: string) => new RegExp(q.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'gi');

/** 상대 경로(rels의 Target)를 ZIP 안 경로로 푼다. */
export function resolvePath(base: string, target: string): string {
  if (target.startsWith('/')) return target.slice(1);
  const parts = base.split('/').slice(0, -1);
  for (const seg of target.split('/')) {
    if (seg === '..') parts.pop();
    else if (seg && seg !== '.') parts.push(seg);
  }
  return parts.join('/');
}
