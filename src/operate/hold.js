// Runs in every frame and every worker of a page from the moment its controls are operated
// (`src/operate/guard.rs`). The browser holds back requests; this holds back what tells the site
// something in another way, and the requests of workers, which it does not always see.
(() => {
  if (self.mochiHolds) return;
  Object.defineProperty(self, 'mochiHolds', { value: true });
  const tell = (address) => self.mochiRefused?.(String(address).slice(0, 2048));
  const hold = (name, methods) => {
    if (self[name]) Object.assign(self[name].prototype, methods);
  };
  const never = () => Promise.reject(new TypeError('Failed'));
  hold('WebSocket', {
    send() {
      tell(this.url);
    },
  });
  hold('RTCDataChannel', { send() {} });
  hold('WebTransport', { createBidirectionalStream: never, createUnidirectionalStream: never });
  if (self.fetchLater) self.fetchLater = () => ({ activated: false });
  if (self.document) return;

  const reads = (method) => /^(GET|HEAD|OPTIONS)$/i.test(method);
  const { fetch } = self;
  self.fetch = async (...asked) => {
    const { method, url } = new Request(...asked);
    if (reads(method)) return fetch(...asked);
    tell(url);
    throw new TypeError('Failed to fetch');
  };
  if (!self.XMLHttpRequest) return;
  const { open, send } = XMLHttpRequest.prototype;
  const writes = new WeakMap();
  hold('XMLHttpRequest', {
    open(method, address, ...rest) {
      if (reads(method)) writes.delete(this);
      else writes.set(this, address);
      return open.call(this, method, address, ...rest);
    },
    send(...body) {
      if (!writes.has(this)) return send.apply(this, body);
      tell(URL.parse(writes.get(this), self.location.href)?.href ?? '');
      this.abort();
    },
  });
})();
