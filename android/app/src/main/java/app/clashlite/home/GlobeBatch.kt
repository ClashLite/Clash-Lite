package app.clashlite.home

import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Shader
import android.os.Build
import kotlin.math.ceil
import kotlin.math.sqrt

private const val BatchSize = 512

// drawVertices 不提供边缘抗锯齿。在尺寸和主题确定时只画一次小笔触，
// 星点和线段复用它的透明边缘，转动过程中无需逐帧创建或上传整张位图。
internal class GlobeBrush(color: Int, width: Float, val points: Boolean = false) {
    private val side = ceil(width).toInt() + 2
    val half = side * .5f
    val paint = Paint(Paint.ANTI_ALIAS_FLAG).also {
        it.color = color
        it.strokeWidth = width
        it.strokeCap = if (points) Paint.Cap.ROUND else Paint.Cap.BUTT
    }
    val texture = Paint(Paint.FILTER_BITMAP_FLAG).apply {
        val image = Bitmap.createBitmap(side, side, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(image)
        if (points) canvas.drawCircle(half, half, width / 2, this@GlobeBrush.paint)
        else canvas.drawLine(0f, half, side.toFloat(), half, this@GlobeBrush.paint)
        shader = BitmapShader(image, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP)
    }
    private val corners = floatArrayOf(0f, 0f, 1f, 0f, 1f, 1f, 0f, 1f)
    val uv = FloatArray(BatchSize * 8) { corners[it % 8] * side }
}

// 一个四边形由两个三角形组成。分批复用定长缓冲区，不按地图大小分配。
internal class GlobeBatch {
    private val vertices = FloatArray(BatchSize * 8)
    private val triangles = intArrayOf(0, 1, 2, 0, 2, 3)
    private val indices = ShortArray(BatchSize * 6) { (it / 6 * 4 + triangles[it % 6]).toShort() }

    fun draw(canvas: Canvas, xy: FloatArray, length: Int, brush: GlobeBrush) {
        if (length == 0) return
        // Android 9 的硬件画布不支持 drawVertices，沿用线段和点缓冲。
        if (Build.VERSION.SDK_INT < 29 || !canvas.isHardwareAccelerated) {
            if (brush.points) canvas.drawPoints(xy, 0, length, brush.paint)
            else canvas.drawLines(xy, 0, length, brush.paint)
            return
        }
        var start = 0
        while (start < length) {
            val end = minOf(start + BatchSize * (if (brush.points) 2 else 4), length)
            val count = fill(vertices, xy, start, end, brush.points, brush.half)
            if (count > 0) canvas.drawVertices(Canvas.VertexMode.TRIANGLES, count * 8,
                vertices, 0, brush.uv, 0, null, 0, indices, 0, count * 6, brush.texture)
            start = end
        }
    }

    companion object {
        fun fill(out: FloatArray, xy: FloatArray, start: Int, end: Int, dots: Boolean, half: Float): Int {
            var i = start
            var j = 0
            while (i < end) {
                val x = xy[i++]
                val y = xy[i++]
                val x0 = if (dots) x - half else x
                val y0 = y
                val x1 = if (dots) x + half else xy[i++]
                val y1 = if (dots) y else xy[i++]
                val dx = x1 - x0
                val dy = y1 - y0
                val length = sqrt(dx * dx + dy * dy)
                if (length < .001f) continue
                val nx = -dy * half / length
                val ny = dx * half / length
                out[j++] = x0 - nx
                out[j++] = y0 - ny
                out[j++] = x1 - nx
                out[j++] = y1 - ny
                out[j++] = x1 + nx
                out[j++] = y1 + ny
                out[j++] = x0 + nx
                out[j++] = y0 + ny
            }
            return j / 8
        }
    }
}
