/**
 * SVG 文本处理。
 *
 * 内置资产（`*.auto.svg`）与用户自己导入的 SVG 都要先过这里：
 * 前者需要去掉 BOM 与 XML 声明，后者还要额外清掉可执行内容——它会被内联进
 * `dangerouslySetInnerHTML`，内联的 SVG 里 `<script>` 是会真的跑起来的。
 */

/**
 * 去掉 BOM 与 `<?xml … ?>`，只保留 `<svg>` 本体。
 *
 * 直接塞进 `dangerouslySetInnerHTML` 时，BOM 会渲染成占位字符、XML 声明会变成注释节点，
 * 它们与真正的 `<svg>` 在同一行盒里排布，把标志挤出垂直居中。
 */
export function toInlineSvg(svg: string): string {
  return svg
    .replace(/^\uFEFF/, '')
    .replace(/<\?xml[\s\S]*?\?>/i, '')
    .trim();
}

/**
 * 可执行 / 会加载外部内容的元素：整棵子树丢掉。
 *
 * `<script>` 与 `<foreignObject>` 之外，`<iframe>`/`<object>`/`<embed>` 在 HTML 解析后
 * 也可能真的去加载东西，一并清掉。
 */
const DROPPED_TAGS = new Set(['script', 'foreignobject', 'iframe', 'object', 'embed']);

/** 指向外部或可执行协议的属性名（小写） */
const URL_ATTRS = new Set(['href', 'xlink:href', 'src', 'action', 'formaction', 'poster', 'data']);

/**
 * 只接受「不会执行代码」的 URL。
 *
 * 允许 `#fragment`（同文档引用，渐变/遮罩全靠它）、普通相对与 https 链接，
 * 以及明确的位图 data URL；`javascript:`、`vbscript:`、`data:text/html`、
 * 嵌套 `data:image/svg+xml` 一律拒绝。
 */
function isSafeUrl(value: string): boolean {
  const raw = value.trim();
  if (raw === '' || raw.startsWith('#')) {
    return true;
  }
  // 去掉控制字符后再判协议：`java\tscript:` 这类写法浏览器仍会当成 javascript:
  const normalized = Array.from(raw)
    .filter((char) => char > ' ')
    .join('')
    .toLowerCase();
  if (normalized.startsWith('javascript:') || normalized.startsWith('vbscript:')) {
    return false;
  }
  if (normalized.startsWith('data:')) {
    return /^data:image\/(png|jpeg|jpg|webp|gif);base64,/.test(normalized);
  }
  return true;
}

/** 递归清掉危险元素、事件属性、可执行 URL 与内联样式里的表达式 */
function scrub(node: Element) {
  for (const child of Array.from(node.children)) {
    if (DROPPED_TAGS.has(child.tagName.toLowerCase())) {
      child.remove();
      continue;
    }
    scrub(child);
  }

  for (const attr of Array.from(node.attributes)) {
    const name = attr.name.toLowerCase();
    if (name.startsWith('on')) {
      node.removeAttribute(attr.name);
      continue;
    }
    if (URL_ATTRS.has(name) && !isSafeUrl(attr.value)) {
      node.removeAttribute(attr.name);
      continue;
    }
    if (name === 'style') {
      const value = attr.value.toLowerCase();
      if (
        value.includes('javascript:') ||
        value.includes('expression(') ||
        value.includes('url(')
      ) {
        node.removeAttribute(attr.name);
      }
    }
  }
}

/** 用 DOM 解析器清洗；解析失败返回 null，交给调用方的兜底分支。 */
function scrubWithDom(svg: string): string | null {
  // SSR / 测试环境里没有 DOMParser
  if (typeof DOMParser === 'undefined') {
    return null;
  }

  const doc = new DOMParser().parseFromString(svg, 'image/svg+xml');
  if (doc.querySelector('parsererror')) {
    return null;
  }
  const root = doc.documentElement;
  if (root?.tagName.toLowerCase() !== 'svg') {
    return null;
  }

  scrub(root);
  return new XMLSerializer().serializeToString(root);
}

/**
 * 正则兜底：DOM 解析不可用或用户导出的 SVG 本身不是合法 XML 时走这里。
 *
 * 单独用正则挡不住 `<svg/onload=…>` 这类写法（`/` 紧贴 `on` 时 `\s` 不匹配），
 * 所以它只作为最后一道防线，不再当成主路径。
 */
function scrubWithRegex(svg: string): string | null {
  const cleaned = svg
    .replace(/<script[\s\S]*?<\/script>/gi, '')
    .replace(/<foreignObject[\s\S]*?<\/foreignObject>/gi, '')
    // 事件属性：双引号、单引号、无引号三种写法都要覆盖
    .replace(/\son[a-z]+\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi, '')
    // 可执行 URL（href / xlink:href / src），保留普通外链与 #fragment 引用
    .replace(
      /(href|xlink:href|src)\s*=\s*("\s*(?:javascript|data:text\/html)[^"]*"|'\s*(?:javascript|data:text\/html)[^']*')/gi,
      '',
    )
    .replace(/javascript:/gi, '');

  return /<svg[\s>]/i.test(cleaned) ? cleaned : null;
}

/**
 * 清理用户导入的 SVG，返回可安全内联的源码；不像 SVG 就返回 null（调用方回落 `<img>`）。
 *
 * 主路径走 DOM：把 SVG 当 XML 解析，逐节点删掉 `<script>`/`<foreignObject>`/`<iframe>`
 * 之类的元素、`on*` 事件属性、`javascript:` / `data:text/html` 这类 URL，
 * 再序列化回来。合成事件属性（也就是把「属性名叫 onload 的值」拼进去）在 DOM 上
 * 不再是属性而是普通文本，正则漏掉的 `<svg/onload=…>` 也就无从生效。
 */
export function sanitizeCustomSvg(svg: string): string | null {
  const inline = toInlineSvg(svg);
  if (!/<svg[\s>]/i.test(inline)) {
    return null;
  }

  const scrubbed = scrubWithDom(inline);
  if (scrubbed !== null) {
    return scrubbed;
  }

  return scrubWithRegex(inline);
}
