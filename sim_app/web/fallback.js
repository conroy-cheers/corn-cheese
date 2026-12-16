// One depth-tested indexed draw, no simulation or controls. The same mesh
// also drives the WebGPU opening.
export function showFallback() {
    const panel = document.getElementById('fallback');
    if (!panel.hidden) return;
    panel.hidden = false;
    document.getElementById('skillet').hidden = true;
    document.getElementById('opening').classList.add('ready');

    const canvas = panel.querySelector('canvas');
    const gl = canvas.getContext('webgl2', { alpha: false, antialias: true });
    if (!gl) return; // Keep the message visible even without accelerated graphics.
    const { mesh, indices } = wireGeometry();
    const vertex = `#version 300 es
        layout(location=0) in vec4 position;
        uniform vec2 orbit, scale;
        out vec4 bary;
        void main() {
            vec3 right = vec3(orbit, 0.);
            vec3 up = vec3(-0.6 * orbit.y, 0.6 * orbit.x, 0.8);
            vec3 eye = cross(right, up);
            vec3 p = position.xyz * 0.25 - vec3(0., 0., 0.056);
            gl_Position = vec4(vec2(dot(right, p), dot(up, p)) * scale, -4. * dot(eye, p), 1.);
            bary = vec4(0.);
            bary[int(round(position.w * 32767.))] = 1.;
        }`;
    // Match the barycentric edge filter in wire.wgsl.
    const fragment = `#version 300 es
        precision highp float;
        in vec4 bary;
        out vec4 color;
        void main() {
            vec4 dx = dFdx(bary), dy = dFdy(bary);
            vec4 grad = sqrt(dx*dx + dy*dy);
            vec4 pixels = abs(bary) / max(grad, vec4(0.00001));
            vec4 strength = step(vec4(0.00001), grad) * (1. - 0.77 * smoothstep(vec4(0.14), vec4(0.76), grad));
            vec4 line = (1. - smoothstep(vec4(0.), vec4(0.84), pixels)) * strength;
            color = vec4(vec3(max(max(line.x, line.y), max(line.z, line.w))), 1.);
        }`;

    function start() {
        const program = gl.createProgram();
        for (const [type, src] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]]) {
            const shader = gl.createShader(type);
            gl.shaderSource(shader, src);
            gl.compileShader(shader);
            gl.attachShader(program, shader);
            gl.deleteShader(shader);
        }
        gl.linkProgram(program);
        if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
            console.warn('WebGL2 wireframe unavailable', gl.getProgramInfoLog(program));
            return;
        }
        gl.useProgram(program);
        const orbit = gl.getUniformLocation(program, 'orbit');
        const scale = gl.getUniformLocation(program, 'scale');
        gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
        gl.bufferData(gl.ARRAY_BUFFER, mesh.subarray(vertexStart, indices), gl.STATIC_DRAW);
        gl.vertexAttribPointer(0, 4, gl.SHORT, true, vertexStride, 0);
        gl.enableVertexAttribArray(0);
        gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gl.createBuffer());
        gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, mesh.subarray(indices), gl.STATIC_DRAW);
        gl.enable(gl.DEPTH_TEST);

        function draw(time) {
            if (gl.isContextLost()) return;
            const ratio = Math.min(devicePixelRatio, 2, 1600 / Math.max(innerWidth, innerHeight));
            const width = Math.round(innerWidth * ratio), height = Math.round(innerHeight * ratio);
            if (canvas.width !== width || canvas.height !== height) {
                canvas.width = width;
                canvas.height = height;
            }
            gl.viewport(0, 0, width, height);
            const fit = Math.min(width / 0.315, height / 0.32);
            gl.uniform2f(scale, 2 * fit / width, 2 * fit / height);
            const angle = 2.35 + time * (Math.PI * 2 / 28000);
            gl.uniform2f(orbit, Math.cos(angle), Math.sin(angle));
            gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
            gl.drawElements(gl.TRIANGLES, (mesh.length - indices) / 2, gl.UNSIGNED_SHORT, 0);
            requestAnimationFrame(draw);
        }
        requestAnimationFrame(draw);
    }
    canvas.addEventListener('webglcontextlost', event => event.preventDefault());
    canvas.addEventListener('webglcontextrestored', start);
    start();
}
