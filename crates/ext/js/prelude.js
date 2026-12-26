(function (g) {
  const fmt = (a) => {
    if (typeof a === 'string') return a;
    try { return JSON.stringify(a); } catch (e) { return String(a); }
  };
  const say = (lvl) => (...a) => __log(lvl, a.map(fmt).join(' '));
  g.console = { log: say('log'), info: say('info'), warn: say('warn'), error: say('error'), debug: say('debug') };

  const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  g.btoa = function (s) {
    s = String(s);
    let o = '';
    for (let i = 0; i < s.length; i += 3) {
      const a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2);
      if (a > 255 || b > 255 || c > 255) throw new Error('btoa: invalid character');
      o += B64[a >> 2] + B64[((a & 3) << 4) | ((b || 0) >> 4)];
      o += i + 1 < s.length ? B64[((b & 15) << 2) | ((c || 0) >> 6)] : '=';
      o += i + 2 < s.length ? B64[c & 63] : '=';
    }
    return o;
  };
  g.atob = function (s) {
    s = String(s).replace(/[\s=]+/g, '');
    let o = '', buf = 0, bits = 0;
    for (const ch of s) {
      const v = B64.indexOf(ch);
      if (v < 0) throw new Error('atob: invalid character');
      buf = (buf << 6) | v; bits += 6;
      if (bits >= 8) { bits -= 8; o += String.fromCharCode((buf >> bits) & 255); }
    }
    return o;
  };

  g.URLSearchParams = class {
    constructor(q) {
      this._m = [];
      String(q || '').replace(/^\?/, '').split('&').filter(Boolean).forEach((p) => {
        const i = p.indexOf('=');
        const k = i < 0 ? p : p.slice(0, i), v = i < 0 ? '' : p.slice(i + 1);
        this._m.push([decodeURIComponent(k.replace(/\+/g, ' ')), decodeURIComponent(v.replace(/\+/g, ' '))]);
      });
    }
    get(k) { const f = this._m.find((x) => x[0] === k); return f ? f[1] : null; }
    has(k) { return this._m.some((x) => x[0] === k); }
    toString() { return this._m.map((x) => encodeURIComponent(x[0]) + '=' + encodeURIComponent(x[1])).join('&'); }
  };
  g.URL = class {
    constructor(u, base) {
      u = String(u);
      if (!/^[a-z][a-z0-9+.-]*:/i.test(u)) {
        if (!base) throw new TypeError('Invalid URL');
        const b = new g.URL(base);
        u = u.startsWith('//') ? b.protocol + u : u.startsWith('/') ? b.origin + u : b.origin + b.pathname.replace(/[^/]*$/, '') + u;
      }
      const m = u.match(/^([a-z][a-z0-9+.-]*:)\/\/([^/?#]*)([^?#]*)(\?[^#]*)?(#.*)?$/i);
      if (!m) throw new TypeError('Invalid URL');
      this.protocol = m[1].toLowerCase(); this.host = m[2]; this.hostname = m[2].replace(/:\d+$/, '');
      this.port = (m[2].match(/:(\d+)$/) || [])[1] || ''; this.pathname = m[3] || '/';
      this.search = m[4] || ''; this.hash = m[5] || ''; this.origin = this.protocol + '//' + this.host;
      this.href = this.origin + this.pathname + this.search + this.hash;
      this.searchParams = new g.URLSearchParams(this.search);
    }
    toString() { return this.href; }
  };

  // ---- DOM ----
  class KElement {
    constructor(d, n) { this._d = d; this._n = n; }
    selectFirst(s) { const r = JSON.parse(__sel(this._d, this._n, String(s), true)); return r.length ? new KElement(this._d, r[0]) : null; }
    select(s) { return JSON.parse(__sel(this._d, this._n, String(s), false)).map((i) => new KElement(this._d, i)); }
    attr(n) { return __attr(this._d, this._n, String(n)); }
    hasAttr(n) { return __attr(this._d, this._n, String(n)) !== ''; }
    get text() { return __text(this._d, this._n); }
    get html() { return __html(this._d, this._n, 1); }
    get innerHtml() { return __html(this._d, this._n, 1); }
    get outerHtml() { return __html(this._d, this._n, 0); }
    get className() { return __attr(this._d, this._n, 'class'); }
    get getHref() { return __attr(this._d, this._n, 'href'); }
    get getSrc() { return __attr(this._d, this._n, 'src') || __attr(this._d, this._n, 'data-src'); }
  }
  g.Element = KElement;
  g.Document = class extends KElement {
    constructor(h) {
      const d = __doc_new(String(h));
      if (d < 0) throw new Error('too many pages parsed in one run');
      super(d, 0);
    }
  };

  // ---- HTTP ----
  const call = (m, u, h, b) => {
    let body = null, kind = 'raw';
    if (b !== undefined && b !== null) {
      if (typeof b === 'string') body = b;
      else {
        body = JSON.stringify(b);
        const ct = Object.keys(h || {}).find((k) => k.toLowerCase() === 'content-type');
        kind = ct && /json/i.test(h[ct]) ? 'json' : 'form';
      }
    }
    const r = JSON.parse(__http(m, String(u), JSON.stringify(h || {}), body, kind));
    if (!r.ok) throw new Error(r.error);
    return r;
  };
  g.__call = call;
  g.Client = class {
    constructor() {}
    async get(u, h) { return this._r('GET', u, h); }
    async post(u, h, b) { return this._r('POST', u, h, b); }
    async put(u, h, b) { return this._r('PUT', u, h, b); }
    async patch(u, h, b) { return this._r('PATCH', u, h, b); }
    async delete(u, h, b) { return this._r('DELETE', u, h, b); }
    async head(u, h) { return this._r('HEAD', u, h); }
    _r(m, u, h, b) {
      const r = call(m, u, h, b);
      return { body: r.body, statusCode: r.status, headers: r.headers, request: { url: String(u) } };
    }
  };

  // ---- Mangayomi base class and helpers ----
  const sub = {
    substringAfter(s, p) { const i = s.indexOf(p); return i < 0 ? s : s.slice(i + p.length); },
    substringAfterLast(s, p) { const i = s.lastIndexOf(p); return i < 0 ? s : s.slice(i + p.length); },
    substringBefore(s, p) { const i = s.indexOf(p); return i < 0 ? s : s.slice(0, i); },
    substringBeforeLast(s, p) { const i = s.lastIndexOf(p); return i < 0 ? s : s.slice(0, i); },
    substringBetween(s, l, r) { const i = s.indexOf(l); if (i < 0) return ''; const j = s.indexOf(r, i + l.length); return j < 0 ? '' : s.slice(i + l.length, j); },
  };
  g.MProvider = class {
    get source() { return g.__source; }
    getHeaders(u) { return {}; }
    getFilterList() { return []; }
    getSourcePreferences() { return []; }
  };
  Object.assign(g.MProvider.prototype, sub);

  let defaults = null, building = false;
  const buildDefaults = () => {
    if (defaults) return defaults;
    defaults = {};
    if (building) return defaults;
    building = true;
    try {
      // A top-level class isn't a property of globalThis, but indirect eval can see it.
      const Ext = (0, eval)('DefaultExtension');
      const list = new Ext().getSourcePreferences() || [];
      for (const p of list) {
        const l = p.listPreference, e = p.editTextPreference, s = p.switchPreferenceCompat || p.checkBoxPreference, m = p.multiSelectListPreference;
        if (l) defaults[p.key] = (l.entryValues || [])[l.valueIndex || 0];
        else if (e) defaults[p.key] = e.value;
        else if (s) defaults[p.key] = s.value;
        else if (m) defaults[p.key] = m.values;
      }
    } catch (err) { /* no defaults */ }
    building = false;
    return defaults;
  };
  g.SharedPreferences = class {
    get(k) { if (k in g.__prefs) return g.__prefs[k]; const d = buildDefaults(); return k in d ? d[k] : null; }
    getString(k, def) { const v = this.get(k); return v === null || v === undefined ? def : String(v); }
    setString(k, v) { g.__prefs[k] = v; }
    set(k, v) { g.__prefs[k] = v; }
  };

  // ---- Sora host functions ----
  const resp = (r) => ({
    ok: r.status >= 200 && r.status < 300, status: r.status, headers: r.headers,
    text: async () => r.body, json: async () => JSON.parse(r.body),
  });
  g.fetchv2 = async (u, h, method, body) => {
    const m = method || (body ? 'POST' : 'GET');
    let b = body;
    if (b && typeof b === 'object') b = JSON.stringify(b);
    return resp(call(m, u, h || {}, b === undefined ? null : b));
  };
  g.fetch = async (u, opts) => {
    opts = opts || {};
    return resp(call(opts.method || 'GET', u, opts.headers || {}, opts.body === undefined ? null : opts.body));
  };
  g.soraFetch = g.fetchv2;
})(globalThis);
