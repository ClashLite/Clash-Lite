package app.clashlite.android

import java.nio.ByteBuffer
import kotlin.math.min

internal class QrFrame(val side: Int, val pixels: ByteArray)

// 只取与正方形预览一致的中心亮度区。不同相机可能有行尾填充，最后一行也可能不含填充。
internal fun cropQrFrame(
    width: Int, height: Int, rowStride: Int, pixelStride: Int, plane: ByteBuffer
): QrFrame? {
    if (width !in 96..8192 || height !in 96..8192 || pixelStride !in 1..8 ||
        rowStride < (width - 1) * pixelStride + 1) return null
    val required = (height - 1L) * rowStride + (width - 1) * pixelStride + 1
    if (plane.remaining() < required) return null
    val crop = min(width, height)
    val side = min(448, crop)
    val start = plane.position() + (height - crop) / 2 * rowStride + (width - crop) / 2 * pixelStride
    val pixels = ByteArray(side * side)
    for (y in 0 until side) {
        val line = start + y * crop / side * rowStride
        for (x in 0 until side) pixels[y * side + x] = plane.get(line + x * crop / side * pixelStride)
    }
    return QrFrame(side, pixels)
}
