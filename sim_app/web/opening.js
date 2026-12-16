// Both rendering paths use the same indexed triangle mesh. The first
// 64 bytes are the opening camera, followed by the vertex count.
const vertexStart = 68, vertexStride = 8;
function wireGeometry() {
    const packed = Uint8Array.fromBase64
        ? Uint8Array.fromBase64(openingMesh)
        : Uint8Array.from(atob(openingMesh), c => c.charCodeAt(0));
    const count = new DataView(packed.buffer).getUint32(64, true);
    // Undo the exporter's per-channel deltas and interleave the GPU data.
    const mesh = new Uint8Array(packed.length);
    mesh.set(packed.subarray(0, vertexStart));
    const deltas = new Uint16Array(packed.buffer, vertexStart);
    const words = new Uint16Array(mesh.buffer, vertexStart);
    let src = 0;
    for (let lane = 0; lane < 4; ++lane) {
        let value = 0;
        for (let i = lane; i < count * 4; i += 4) words[i] = value += deltas[src++];
    }
    let index = 0;
    for (; src < words.length; ++src) words[src] = index += deltas[src];
    return { mesh, indices: vertexStart + count * vertexStride };
}

// scripts/build-web prepends the live renderer's wire() function.
// A separate, short-lived device lets this draw race the WASM download
// without consuming wgpu's adapter.
export async function opening(container) {
    const adapter = await navigator.gpu.requestAdapter({ powerPreference: 'high-performance' });
    const ready = () => container.classList.contains('ready');
    if (!adapter || ready()) return;
    const device = await adapter.requestDevice();
    const canvas = document.createElement('canvas');
    const release = () => {
        canvas.remove();
        device.destroy();
    };
    if (ready()) return release();
    try {
        const side = Math.min(container.clientWidth, container.clientHeight / 0.71);
        canvas.width = canvas.height = Math.min(2048, Math.ceil(side * (navigator.maxTouchPoints ? 1.1 : devicePixelRatio)));
        const context = canvas.getContext('webgpu');
        const format = navigator.gpu.getPreferredCanvasFormat();
        context.configure({ device, format });
        const module = device.createShaderModule({ label: 'Opening wireframe', code: wire + `
            @group(0) @binding(0) var<uniform> view: mat4x4f;
            struct Vertex {
                @builtin(position) clip: vec4f,
                @location(0) bary: vec4f,
            }
            @vertex fn project(@location(0) p: vec4f) -> Vertex {
                let clip = view * vec4f(p.xyz * 0.25, 1.);
                return Vertex(vec4f(clip.xy * 0.71, clip.zw), corner(u32(round(p.w * 32767.))));
            }
            @fragment fn lines(v: Vertex) -> @location(0) vec4f {
                return vec4f(vec3f(wire(v.bary)), 1.);
            }` });
        const pipeline = device.createRenderPipeline({
            layout: 'auto',
            vertex: { module, entryPoint: 'project', buffers: [{ arrayStride: vertexStride, attributes: [
                { shaderLocation: 0, offset: 0, format: 'snorm16x4' },
            ] }] },
            fragment: { module, entryPoint: 'lines', targets: [{ format }] },
            depthStencil: { format: 'depth24plus', depthWriteEnabled: true, depthCompare: 'less' },
        });
        const depth = device.createTexture({
            size: [canvas.width, canvas.height], format: 'depth24plus',
            usage: GPUTextureUsage.RENDER_ATTACHMENT,
        });
        const { mesh, indices } = wireGeometry();
        const buffer = device.createBuffer({
            size: Math.ceil(mesh.byteLength / 4) * 4, mappedAtCreation: true,
            usage: GPUBufferUsage.VERTEX | GPUBufferUsage.INDEX | GPUBufferUsage.UNIFORM,
        });
        new Uint8Array(buffer.getMappedRange()).set(mesh);
        buffer.unmap();
        container.append(canvas);
        const encoder = device.createCommandEncoder();
        const pass = encoder.beginRenderPass({
            label: 'Opening wireframe',
            colorAttachments: [{ view: context.getCurrentTexture().createView(),
                loadOp: 'clear', clearValue: [0, 0, 0, 1], storeOp: 'store' }],
            depthStencilAttachment: { view: depth.createView(),
                depthLoadOp: 'clear', depthClearValue: 1, depthStoreOp: 'discard' },
        });
        pass.setPipeline(pipeline);
        pass.setBindGroup(0, device.createBindGroup({
            layout: pipeline.getBindGroupLayout(0),
            entries: [{ binding: 0, resource: { buffer, size: 64 } }],
        }));
        pass.setVertexBuffer(0, buffer, vertexStart, indices - vertexStart);
        pass.setIndexBuffer(buffer, 'uint16', indices);
        pass.drawIndexed((mesh.byteLength - indices) / 2);
        pass.end();
        device.queue.submit([encoder.finish()]);
        depth.destroy();
        buffer.destroy();
        container.addEventListener('transitionend', release, { once: true });
        await device.queue.onSubmittedWorkDone();
        await new Promise(resolve => requestAnimationFrame(resolve));
    } catch (error) {
        release();
        throw error;
    }
}
