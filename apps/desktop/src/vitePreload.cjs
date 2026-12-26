// Build-environment shim for restricted Windows runners. Vite probes mapped
// network drives by spawning `net use`; in sandboxed CI that spawn can be denied
// synchronously. Reporting "no mapped drives" is safe for a local workspace.
const childProcess = require('node:child_process');

const originalExec = childProcess.exec;
const Module = require('node:module');
const originalLoad = Module._load;

childProcess.exec = function sonoraExec(command, options, callback) {
  if (typeof command === 'string' && command.trim().toLowerCase() === 'net use') {
    const done = typeof options === 'function' ? options : callback;
    if (typeof done === 'function') {
      process.nextTick(() => done(new Error('net use probe skipped by build shim'), '', ''));
    }
    return {
      on() { return this; },
      once() { return this; },
      kill() { return true; },
      unref() { return this; },
      stdout: null,
      stderr: null,
    };
  }
  return originalExec.apply(this, arguments);
};

// Vite's define replacement calls esbuild.transform() even when all JSX/TS
// transforms are handled by Babel. In a restricted runner that spawns an
// esbuild service and is denied, substitute literal defines in-process.
const EMPTY_SOURCE_MAP = '{"version":3,"sources":[],"names":[],"mappings":""}';

function substituteDefines(code, define) {
  let output = code;
  for (const [key, replacement] of Object.entries(define || {})) {
    if (typeof replacement !== 'string' || !key) continue;
    const escaped = key.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const before = /^[\w$]/.test(key) ? '(?<![\\w$.])' : '';
    const after = /[\w$]$/.test(key) ? '(?![\\w$])' : '';
    output = output.replace(new RegExp(before + escaped + after, 'g'), replacement);
  }
  return output;
}

Module._load = function sonoraLoad(request, parent, isMain) {
  const loaded = originalLoad.apply(this, arguments);
  if (request === 'esbuild' && loaded && !loaded.__sonoraDefineShim) {
    const originalTransform = loaded.transform;
    try {
      loaded.transform = async function sonoraTransform(code, options = {}) {
        if (options && options.define && (!options.loader || options.loader === 'js')) {
          return {
            code: substituteDefines(String(code), options.define),
            map: options.sourcemap ? EMPTY_SOURCE_MAP : '',
            warnings: [],
          };
        }
        return originalTransform.call(loaded, code, options);
      };
      loaded.__sonoraDefineShim = true;
    } catch {
      // If the export is read-only, leave esbuild untouched.
    }
  }
  return loaded;
};

function patchEsbuildExports(esbuild) {
  if (!esbuild || esbuild.__sonoraDefineShim) return esbuild;
  const originalTransform = esbuild.transform;
  const originalTransformSync = esbuild.transformSync;
  const patchedTransform = async function sonoraTransform(code, options = {}) {
    if (options && options.define && (!options.loader || options.loader === 'js')) {
      return {
        code: substituteDefines(String(code), options.define),
        map: options.sourcemap ? EMPTY_SOURCE_MAP : '',
        warnings: [],
      };
    }
    return originalTransform.call(esbuild, code, options);
  };
  const patchedTransformSync = function sonoraTransformSync(code, options = {}) {
    if (options && options.define && (!options.loader || options.loader === 'js')) {
      return {
        code: substituteDefines(String(code), options.define),
        map: options.sourcemap ? EMPTY_SOURCE_MAP : '',
        warnings: [],
      };
    }
    return originalTransformSync.call(esbuild, code, options);
  };
  try {
    const wrapped = Object.create(Object.getPrototypeOf(esbuild));
    const descriptors = Object.getOwnPropertyDescriptors(esbuild);
    delete descriptors.transform;
    delete descriptors.transformSync;
    Object.defineProperties(wrapped, descriptors);
    Object.defineProperty(wrapped, 'transform', { value: patchedTransform, enumerable: true, configurable: true, writable: true });
    Object.defineProperty(wrapped, 'transformSync', { value: patchedTransformSync, enumerable: true, configurable: true, writable: true });
    Object.defineProperty(wrapped, '__sonoraDefineShim', { value: true, enumerable: false });
    return wrapped;
  } catch {
    return esbuild;
  }
}

// ESM `import { transform } from 'esbuild'` bypasses Module._load. Patch at the
// CJS loader boundary so Vite's static ESM import receives the wrapped export.
const originalJsLoader = Module._extensions['.js'];
Module._extensions['.js'] = function sonoraJsLoader(module, filename) {
  originalJsLoader.apply(this, arguments);
  if (String(filename).replace(/\\/g, '/').endsWith('/node_modules/esbuild/lib/main.js')) {
    module.exports = patchEsbuildExports(module.exports);
  }
};

if (typeof Module.registerHooks === 'function') {
  const fs = require('node:fs');
  const { fileURLToPath } = require('node:url');
  const esbuildPatch = `
;(function sonoraDefineShimFactory() {
  var e = module.exports;
  if (!e || e.__sonoraDefineShim) return;
  var ot = e.transform;
  var empty = '{"version":3,"sources":[],"names":[],"mappings":""}';
  function sub(code, define) {
    var out = code;
    Object.keys(define || {}).forEach(function (key) {
      var replacement = define[key];
      if (typeof replacement !== 'string' || !key) return;
      var escaped = key.replace(/[.*+?^\${}()|[\\]\\\\]/g, '\\\\$&');
      var before = /^[\\w$]/.test(key) ? '(?<![\\\\w$.])' : '';
      var after = /[\\w$]$/.test(key) ? '(?![\\\\w$])' : '';
      out = out.replace(new RegExp(before + escaped + after, 'g'), replacement);
    });
    return out;
  }
  var pt = async function (code, options) {
    options = options || {};
    if (options.define && (!options.loader || options.loader === 'js')) {
      return { code: sub(String(code), options.define), map: options.sourcemap ? empty : '', warnings: [] };
    }
    return ot.call(e, code, options);
  };
  try {
    var w = Object.create(Object.getPrototypeOf(e));
    var d = Object.getOwnPropertyDescriptors(e);
    delete d.transform;
    delete d.transformSync;
    Object.defineProperties(w, d);
    Object.defineProperty(w, 'transform', { value: pt, enumerable: true, configurable: true, writable: true });
    Object.defineProperty(w, '__sonoraDefineShim', { value: true, enumerable: false });
    module.exports = w;
  } catch (_) {}
})();
`;
  Module.registerHooks({
    load(url, context, nextLoad) {
      if (process.env.SONORA_DEBUG_PRELOAD) console.error('[sonora preload load]', url);
      if (
        typeof url === 'string' &&
        url.startsWith('file:') &&
        url.replace(/\\/g, '/').endsWith('/node_modules/esbuild/lib/main.js')
      ) {
        const original = fs.readFileSync(fileURLToPath(url), 'utf8');
        if (!original.includes('sonoraDefineShimFactory')) {
          return { format: 'commonjs', source: original + esbuildPatch, shortCircuit: true };
        }
      }
      return nextLoad(url, context);
    },
  });
}
