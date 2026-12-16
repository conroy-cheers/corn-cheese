
// App-local helpers appended to the wasm-bindgen module by scripts/build-web.
// An exposed WebGPU API can still lack a usable adapter or reject the
// simulation's device request. Only the main renderer decides availability.
async function requireGpu(request) {
    try {
        const gpu = await request();
        if (!gpu) showFallback();
        return gpu;
    } catch (error) {
        showFallback();
        throw error;
    }
}

function requestSkilletDevice(adapter, descriptor) {
    // wgpu 0.19 still requests this retired WebGPU limit.
    delete descriptor.requiredLimits.maxInterStageShaderComponents;
    return requireGpu(() => adapter.requestDevice(descriptor)).then(device => {
        device.addEventListener('uncapturederror', e => reportGpuError('WebGPU', e.error.message));
        device.lost.then(info => reportGpuError('WebGPU device lost. Reload to retry.', info.message));
        return device;
    });
}

function compileSkilletShader(device, method, descriptor) {
    const stage = descriptor.compute || descriptor.fragment || descriptor.vertex;
    const name = stage?.entryPoint || descriptor.label || method;
    device.pushErrorScope('validation');
    try {
        return device[method](descriptor);
    } finally {
        device.popErrorScope().then(error => {
            if (error) reportGpuError(name, error.message, true);
        });
    }
}

let gpuErrorPriority = 0;
function reportGpuError(name, message, scoped = false) {
    // WebKit can prepend thousands of lines of generated Metal to a
    // two-line compiler diagnostic. Keep the useful part on the first screen.
    const marker = ' - error ';
    const index = message.lastIndexOf(marker);
    const metal = message.includes('generated metal:');
    const priority = (metal ? 4 : 1) + Number(scoped);
    if (gpuErrorPriority >= priority) return;
    gpuErrorPriority = priority;
    let detail = message;
    if (metal) {
        detail = index >= 0 ? message.slice(index + marker.length) : message.slice(-1600);
        const first = detail.search(/[^\n]*error:/i);
        if (first > 0) detail = detail.slice(first);
    }
    const status = document.getElementById('status');
    status.textContent = name + '\n\n' + detail.slice(0, 1800);
    status.scrollTop = 0;
    console.error(name, message);
}
