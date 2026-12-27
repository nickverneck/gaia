// wasm-bindgen lends the input only for this call. Blob snapshots it before
// the first await. Keep each leaf bounded even for a forged gzip size trailer.
export async function inflate(bytes, limit) {
    if (typeof DecompressionStream !== "function" || typeof Blob !== "function" || typeof Blob.prototype.stream !== "function")
        return null;
    if (bytes.length < 18) throw new Error("Truncated gzip tile");
    const size = new DataView(bytes.buffer, bytes.byteOffset, bytes.length)
        .getUint32(bytes.length - 4, true);
    if (size > limit) throw new Error("Oversized gzip tile");
    // Limit extra JS staging to 2 MiB per job. Larger leaves use the Rust reader.
    if (size > 2 * 1024 * 1024) return null;
    const reader = new Blob([bytes]).stream()
        .pipeThrough(new DecompressionStream("gzip")).getReader();
    const data = new Uint8Array(size);
    let offset = 0;
    for (;;) {
        const {value, done} = await reader.read();
        if (done) break;
        if (offset + value.length > size) {
            await reader.cancel();
            throw new Error("Gzip tile exceeds declared length");
        }
        data.set(value, offset);
        offset += value.length;
    }
    if (offset !== size) throw new Error("Incomplete gzip tile");
    return data;
}
