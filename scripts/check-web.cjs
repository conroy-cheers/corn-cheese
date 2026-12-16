// Run against the served release build. All instrumentation stays in this test.
const assert = require('node:assert/strict');
const { chromium } = require(process.env.PLAYWRIGHT_CORE || 'playwright-core');

async function check(browser) {
  const page = await browser.newPage({
    viewport: { width: 960, height: 700 }, hasTouch: true, isMobile: true, deviceScaleFactor: 3,
  });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', msg => { if (msg.type() === 'error') errors.push(msg.text()); });
  await page.addInitScript(() => {
    // Exercise winit's WebKit resize path on a high-DPI viewport.
    delete ResizeObserverEntry.prototype.devicePixelContentBoxSize;
    const s = window.stats = { frames: 0, maxSteps: 0, updates: 0, menus: 0, invalid: false };
    function observe(proto, name, visit) {
      const original = proto[name];
      proto[name] = function (...args) {
        const value = original.apply(this, args);
        visit(this, value, ...args);
        return value;
      };
    }
    observe(GPUQueue.prototype, 'writeBuffer', (_, result, buffer, offset, data, start = 0) => {
      if (buffer.label !== 'bowl parameters' || offset !== 0) return;
      const bytes = (data.byteOffset || 0) + start * (data.BYTES_PER_ELEMENT || 1);
      const counts = new Uint32Array(data.buffer || data, bytes, 3);
      s.maxSteps = Math.max(s.maxSteps, counts[2]);
    });
    observe(GPUCanvasContext.prototype, 'getCurrentTexture', ctx => {
      if (ctx.canvas.id === 'skillet') s.frames++;
    });
    observe(GPUDevice.prototype, 'createShaderModule', (_, module, desc) => {
      if (/\batomicCompareExchangeWeak\s*\(/.test(desc.code)) {
        console.error('WebKit Metal compiler cannot lower compare-exchange in ' + desc.label);
      }
    });
    observe(GPUCommandEncoder.prototype, 'beginComputePass', (_, pass, desc) => {
      if (desc?.label === 'bowl mechanics') s.updates++;
    });
    observe(GPUCommandEncoder.prototype, 'beginRenderPass', (_, pass, desc) => {
      if (desc?.label === 'Bowl controls') s.menus++;
      if (desc?.label === 'Opening wireframe') s.opening = true;
    });
    // Read the actual solver pose and rejection flag from the app's own telemetry.
    observe(GPUBuffer.prototype, 'getMappedRange', (buffer, range) => {
      if (buffer.label !== 'bowl telemetry') return;
      s.height = new Float32Array(range)[2];
      s.invalid ||= new Uint32Array(range)[27] !== 0;
    });
  });
  // Hold the WASM request until the opening is on screen. A cached or
  // fast local build must not hide a dependency on solver initialization.
  let release;
  const gate = new Promise(resolve => { release = resolve; });
  await page.route('**/sim_app_bg.wasm', async route => {
    await gate;
    await route.continue();
  });
  await page.goto(process.argv[2] || 'http://127.0.0.1:8000/', { waitUntil: 'domcontentloaded' });
  try {
    const opening = page.locator('#opening canvas');
    await page.waitForFunction(() => stats.opening);
    assert.ok(await opening.isVisible());
    assert.equal(await page.evaluate(() => stats.frames), 0);
    release();
    await page.waitForFunction(() => stats.height > 0.05 && stats.frames >= 12);
    await opening.waitFor({ state: 'detached' });
    await page.mouse.move(375, 426);
    await page.mouse.down();
    await page.waitForFunction(() => stats.height < 0.02);
    await page.mouse.move(490, 388, { steps: 20 });
    await page.mouse.up();
    await page.waitForFunction(() => stats.height > 0.05);
    await page.setViewportSize({ width: 430, height: 750 });
    await page.waitForFunction(() => {
      const canvas = document.querySelector('canvas');
      return canvas.height > canvas.width && canvas.width > innerWidth &&
        canvas.width * canvas.height <= 392000;
    });
    const cdp = await page.context().newCDPSession(page);
    const touch = (type, touchPoints) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints });
    await touch('touchStart', [{ x: 167, y: 412 }]);
    await page.waitForFunction(() => stats.height < 0.02);
    await touch('touchMove', [{ x: 222, y: 390 }]);
    await touch('touchEnd', []);
    await page.waitForFunction(() => stats.height > 0.05);
    const active = await page.evaluate(() => stats);
    assert.equal(active.menus, 0);
    assert.ok(active.maxSteps > 0 && active.maxSteps <= 4);
    assert.equal(active.updates, active.frames);
    await page.keyboard.press('Space');
    await page.keyboard.press('h');
    await page.waitForFunction(() => stats.menus >= 3);
    const paused = await page.evaluate(() => stats);
    await page.waitForFunction(n => stats.frames >= n + 5, paused.frames);
    assert.equal(await page.evaluate(() => stats.updates), paused.updates);
    await page.keyboard.press('h');
    await page.keyboard.press('Space');
    await page.waitForFunction(n => stats.updates >= n + 5, paused.updates);
    const resumed = await page.evaluate(() => stats);
    assert.equal(resumed.invalid, false);
    await page.waitForFunction(n => stats.frames >= n + 5, resumed.frames);
    assert.equal(await page.evaluate(() => stats.menus), resumed.menus);
    assert.equal(await page.locator('#status').textContent(), '');
    assert.ok(await page.locator('#fallback').isHidden());
    assert.deepEqual(errors, []);
    console.log('WebGPU passed early wireframe, mouse, touch, resize, pause, menu and resume.', active);
  } catch (error) {
    release();
    console.error(await page.locator('#status').textContent(), errors);
    throw error;
  } finally {
    await page.close();
  }
}

async function checkFallback(browser, mode) {
  const page = await browser.newPage({ viewport: { width: 430, height: 750 } });
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  let wasm = false;
  page.on('request', request => { if (request.url().endsWith('.wasm')) wasm = true; });
  await page.addInitScript(mode => {
    if (mode === 'adapter') {
      GPU.prototype.requestAdapter = async () => null;
    } else if (mode === 'device') {
      GPUAdapter.prototype.requestDevice = async () => { throw new Error('Device unavailable'); };
    } else {
      Object.defineProperty(navigator, 'gpu', { value: undefined });
      if (mode === 'both') HTMLCanvasElement.prototype.getContext = () => null;
    }
    // Check actual visible edges and motion, independent of the message overlay.
    const proto = WebGL2RenderingContext.prototype;
    // Verify the baked snapshot after decoding. Each indexed triangle
    // must have three distinct corner slots for barycentric edge distances.
    const upload = proto.bufferData;
    let vertices;
    proto.bufferData = function (target, data, usage) {
      if (mode === 'missing') {
        const words = new Uint16Array(data.buffer, data.byteOffset, data.byteLength / 2);
        if (target === this.ARRAY_BUFFER) vertices = words;
        if (target === this.ELEMENT_ARRAY_BUFFER) {
          const slot = i => vertices[4 * words[i] + 3];
          window.validCorners = words.length > 0 && words.length % 3 === 0;
          for (let i = 0; i < words.length; i += 3) {
            const a = slot(i), b = slot(i + 1), c = slot(i + 2);
            if (!(a < 4 && b < 4 && c < 4 && a !== b && b !== c && a !== c)) {
              window.validCorners = false;
              break;
            }
          }
        }
      }
      return upload.call(this, target, data, usage);
    };
    const draw = proto.drawElements;
    let first;
    proto.drawElements = function (...args) {
      draw.apply(this, args);
      if (window.turning) return;
      const pixels = new Uint8Array(this.drawingBufferWidth * this.drawingBufferHeight * 4);
      this.readPixels(0, 0, this.drawingBufferWidth, this.drawingBufferHeight,
        this.RGBA, this.UNSIGNED_BYTE, pixels);
      let lit = 0, changed = 0;
      for (let i = 0; i < pixels.length; i += 4) {
        if (pixels[i] > 128) lit++;
        if (first && Math.abs(pixels[i] - first[i]) > 64) changed++;
      }
      if (!first) first = pixels;
      window.turning = lit > 500 && changed > 500;
    };
  }, mode);
  try {
    await page.goto(process.argv[2] || 'http://127.0.0.1:8000/');
    const panel = page.locator('#fallback');
    await panel.waitFor({ state: 'visible' });
    assert.equal(await panel.locator('h1').textContent(), 'WebGPU not available :(');
    assert.equal(await panel.locator('p').textContent(), 'Get a newer browser');
    assert.ok(await page.locator('#skillet').isHidden());
    assert.equal(await panel.evaluate(el => getComputedStyle(el).pointerEvents), 'none');
    if (mode !== 'both') await page.waitForFunction(() => window.turning);
    if (mode === 'missing') assert.equal(await page.evaluate(() => window.validCorners), true);
    if (mode === 'missing' || mode === 'both') assert.equal(wasm, false);
    assert.deepEqual(errors, []);
  } finally {
    await page.close();
  }
}

async function main() {
  const browser = await chromium.launch({
    executablePath: process.env.CHROMIUM,
    args: process.platform === 'linux' ? ['--enable-features=Vulkan', '--use-angle=vulkan'] : [],
  });
  try {
    await check(browser);
    for (const mode of ['missing', 'adapter', 'device', 'both']) await checkFallback(browser, mode);
    console.log('WebGL2 rotation, unavailable adapter/device and text-only fallback passed.');
  } finally { await browser.close(); }
}

main().catch(error => { console.error(error); process.exitCode = 1; });
