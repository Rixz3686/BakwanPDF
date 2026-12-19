import { useEffect, useRef, useState } from "react";
import { isTauriRuntime } from "../../services/tauriApi";
import type { EnhanceParams } from "../../types/bakwan";

interface ScannerGlCanvasProps {
  sourceImg: HTMLImageElement | null;
  baseParams: EnhanceParams;
  liveParams: EnhanceParams;
  className?: string;
  onFallback: () => void;
}

const VERT_SRC = `#version 300 es
in vec2 aPos;
out vec2 vUv;
void main() {
  vUv = vec2(aPos.x * 0.5 + 0.5, 0.5 - aPos.y * 0.5);
  gl_Position = vec4(aPos, 0.0, 1.0);
}`;

const FRAG_SRC = `#version 300 es
precision highp float;
in vec2 vUv;
out vec4 outColor;

uniform sampler2D uTex;
uniform vec2 uTexelSize;
uniform float uDeltaBrightness;
uniform float uRatioContrast;
uniform float uDeltaSharpness;
uniform float uDeltaSaturation;
uniform float uDeltaExposure;
uniform float uDeltaWhiteBalance;

void main() {
  vec3 c = texture(uTex, vUv).rgb;

  if (uDeltaSharpness > 0.01) {
    vec3 blur = (
      texture(uTex, vUv + vec2(uTexelSize.x, 0.0)).rgb +
      texture(uTex, vUv - vec2(uTexelSize.x, 0.0)).rgb +
      texture(uTex, vUv + vec2(0.0, uTexelSize.y)).rgb +
      texture(uTex, vUv - vec2(0.0, uTexelSize.y)).rgb
    ) * 0.25;
    c = clamp(c + (c - blur) * (uDeltaSharpness * 1.4), 0.0, 1.0);
  }

  if (abs(uDeltaExposure) > 0.005) {
    c = clamp(c * exp2(uDeltaExposure), 0.0, 1.0);
  }

  if (abs(uDeltaWhiteBalance) > 0.005) {
    c.r = clamp(c.r * (1.0 + uDeltaWhiteBalance * 0.18), 0.0, 1.0);
    c.b = clamp(c.b * (1.0 - uDeltaWhiteBalance * 0.18), 0.0, 1.0);
  }

  if (abs(uDeltaSaturation) > 0.005) {
    float l = dot(c, vec3(0.299, 0.587, 0.114));
    c = clamp(mix(vec3(l), c, 1.0 + uDeltaSaturation), 0.0, 1.0);
  }

  c = clamp((c - 0.5) * uRatioContrast + 0.5 + uDeltaBrightness, 0.0, 1.0);
  outColor = vec4(c, 1.0);
}`;

function compileShader(
  gl: WebGL2RenderingContext,
  type: number,
  src: string,
): WebGLShader | null {
  const sh = gl.createShader(type);
  if (!sh) return null;
  gl.shaderSource(sh, src);
  gl.compileShader(sh);
  if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
    gl.deleteShader(sh);
    return null;
  }
  return sh;
}

export function ScannerGlCanvas({
  sourceImg,
  baseParams,
  liveParams,
  className,
  onFallback,
}: ScannerGlCanvasProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const glRef = useRef<{
    gl: WebGL2RenderingContext;
    program: WebGLProgram;
    tex: WebGLTexture;
    buf: WebGLBuffer;
    width: number;
    height: number;
  } | null>(null);
  const [texReady, setTexReady] = useState(false);

  useEffect(() => {
    if (!isTauriRuntime()) {
      onFallback();
      return;
    }
    const canvas = canvasRef.current;
    if (!canvas) return;
    const gl = canvas.getContext("webgl2", {
      alpha: false,
      antialias: false,
      powerPreference: "high-performance",
    });
    if (!gl) {
      onFallback();
      return;
    }

    const vs = compileShader(gl, gl.VERTEX_SHADER, VERT_SRC);
    const fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAG_SRC);
    if (!vs || !fs) {
      if (vs) gl.deleteShader(vs);
      if (fs) gl.deleteShader(fs);
      onFallback();
      return;
    }

    const program = gl.createProgram();
    if (!program) {
      gl.deleteShader(vs);
      gl.deleteShader(fs);
      onFallback();
      return;
    }
    gl.attachShader(program, vs);
    gl.attachShader(program, fs);
    gl.linkProgram(program);
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      gl.deleteProgram(program);
      onFallback();
      return;
    }

    const buf = gl.createBuffer();
    const tex = gl.createTexture();
    if (!buf || !tex) {
      if (buf) gl.deleteBuffer(buf);
      if (tex) gl.deleteTexture(tex);
      gl.deleteProgram(program);
      onFallback();
      return;
    }

    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(
      gl.ARRAY_BUFFER,
      new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]),
      gl.STATIC_DRAW,
    );
    const loc = gl.getAttribLocation(program, "aPos");
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);

    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);

    glRef.current = { gl, program, tex, buf, width: 0, height: 0 };

    return () => {
      gl.deleteTexture(tex);
      gl.deleteBuffer(buf);
      gl.deleteProgram(program);
      glRef.current = null;
    };
  }, [onFallback]);

  useEffect(() => {
    const ctx = glRef.current;
    const canvas = canvasRef.current;
    if (!ctx || !canvas || !sourceImg || !sourceImg.complete || sourceImg.naturalWidth === 0) {
      setTexReady(false);
      return;
    }
    try {
      const w = sourceImg.naturalWidth;
      const h = sourceImg.naturalHeight;
      canvas.width = w;
      canvas.height = h;
      ctx.width = w;
      ctx.height = h;
      ctx.gl.viewport(0, 0, w, h);
      ctx.gl.bindTexture(ctx.gl.TEXTURE_2D, ctx.tex);
      ctx.gl.texImage2D(
        ctx.gl.TEXTURE_2D,
        0,
        ctx.gl.RGBA,
        ctx.gl.RGBA,
        ctx.gl.UNSIGNED_BYTE,
        sourceImg,
      );
      setTexReady(true);
    } catch {
      onFallback();
    }
  }, [sourceImg, sourceImg?.src, onFallback]);

  useEffect(() => {
    if (!texReady || !glRef.current) return;
    const rafId = requestAnimationFrame(() => {
      const ctx = glRef.current;
      if (!ctx || ctx.width <= 0 || ctx.height <= 0) return;
      const { gl, program, tex, width, height } = ctx;
      gl.useProgram(program);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.uniform1i(gl.getUniformLocation(program, "uTex"), 0);
      gl.uniform2f(
        gl.getUniformLocation(program, "uTexelSize"),
        1 / width,
        1 / height,
      );

      gl.uniform1f(
        gl.getUniformLocation(program, "uDeltaBrightness"),
        liveParams.brightness - baseParams.brightness,
      );
      gl.uniform1f(
        gl.getUniformLocation(program, "uRatioContrast"),
        liveParams.contrast / Math.max(0.05, baseParams.contrast),
      );
      gl.uniform1f(
        gl.getUniformLocation(program, "uDeltaSharpness"),
        Math.max(0, liveParams.sharpness - baseParams.sharpness),
      );
      gl.uniform1f(
        gl.getUniformLocation(program, "uDeltaSaturation"),
        (liveParams.saturation ?? 0) - (baseParams.saturation ?? 0),
      );
      gl.uniform1f(
        gl.getUniformLocation(program, "uDeltaExposure"),
        (liveParams.exposure ?? 0) - (baseParams.exposure ?? 0),
      );
      gl.uniform1f(
        gl.getUniformLocation(program, "uDeltaWhiteBalance"),
        (liveParams.white_balance ?? 0) - (baseParams.white_balance ?? 0),
      );

      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    });

    return () => cancelAnimationFrame(rafId);
  }, [texReady, baseParams, liveParams]);

  return (
    <canvas
      ref={canvasRef}
      className={className}
      style={{ display: texReady ? "block" : "none" }}
    />
  );
}
