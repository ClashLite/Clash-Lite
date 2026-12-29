package app.clashlite.android

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.SurfaceTexture
import android.hardware.camera2.*
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.media.ImageReader
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.HandlerThread
import android.os.SystemClock
import android.util.Size
import android.view.Surface
import android.view.TextureView
import kotlin.math.abs

/** 仅由 Compose 的 AndroidView 构造，必须显式提供相机回调，不支持从 XML 加载。 */
@android.annotation.SuppressLint("ViewConstructor")
internal class QrPreview(
    context: Context, private val frame: (QrFrame) -> Unit, private val unavailable: () -> Unit
) : TextureView(context), TextureView.SurfaceTextureListener {
    private val main = Handler(Looper.getMainLooper())
    private var camera: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var preview: Surface? = null
    private var reader: ImageReader? = null
    private var worker: Handler? = null
    private var size: Size? = null
    private var sensor = 0
    @Volatile private var closed = false

    init { surfaceTextureListener = this }

    override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) {
        if (closed || preview != null) return
        try {
            val manager = context.getSystemService(CameraManager::class.java) ?: return fail()
            val cameras = manager.cameraIdList.map { it to manager.getCameraCharacteristics(it) }
            val (id, info) = cameras.firstOrNull {
                it.second[CameraCharacteristics.LENS_FACING] == CameraCharacteristics.LENS_FACING_BACK
            } ?: cameras.firstOrNull() ?: return fail()
            val map = info[CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP] ?: return fail()
            val outputs = map.getOutputSizes(SurfaceTexture::class.java)?.toSet() ?: return fail()
            val dimensions = map.getOutputSizes(ImageFormat.YUV_420_888)
                ?.filter { it in outputs && minOf(it.width, it.height) >= 240 && maxOf(it.width, it.height) <= 1920 }
                ?.minByOrNull { abs(it.width - 1280) + abs(it.height - 720) } ?: return fail()
            size = dimensions
            sensor = info[CameraCharacteristics.SENSOR_ORIENTATION] ?: 0
            texture.setDefaultBufferSize(dimensions.width, dimensions.height)
            transform(width, height)
            preview = Surface(texture)
            val thread = HandlerThread("ClashLite-QR").apply { start() }
            val handler = Handler(thread.looper)
            worker = handler
            val analysis = ImageReader.newInstance(dimensions.width, dimensions.height, ImageFormat.YUV_420_888, 2)
            reader = analysis
            var last = 0L
            analysis.setOnImageAvailableListener({ source ->
                try {
                    if (closed) return@setOnImageAvailableListener
                    source.acquireLatestImage()?.use { image ->
                        val now = SystemClock.elapsedRealtime()
                        if (now - last < 280) return@use
                        last = now
                        val plane = image.planes[0]
                        cropQrFrame(image.width, image.height, plane.rowStride, plane.pixelStride, plane.buffer)
                            ?.let { if (!closed) frame(it) }
                    }
                } catch (_: IllegalStateException) {
                    main.post { fail() }
                }
            }, handler)
            if (context.checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) return fail()
            manager.openCamera(id, object : CameraDevice.StateCallback() {
                override fun onOpened(device: CameraDevice) {
                    if (closed) return device.close()
                    camera = device
                    configure(device, listOf(requireNotNull(preview), analysis.surface))
                }
                override fun onDisconnected(device: CameraDevice) { device.close(); fail() }
                override fun onError(device: CameraDevice, error: Int) { device.close(); fail() }
            }, main)
        } catch (_: CameraAccessException) {
            fail()
        } catch (_: RuntimeException) {
            fail()
        }
    }

    private fun configure(device: CameraDevice, outputs: List<Surface>) {
        try {
            val request = device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply {
                outputs.forEach(::addTarget)
            }.build()
            val callback = object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(active: CameraCaptureSession) {
                    if (closed) return active.close()
                    session = active
                    try {
                        active.setRepeatingRequest(request, null, null)
                    } catch (_: CameraAccessException) {
                        fail()
                    } catch (_: RuntimeException) {
                        fail()
                    }
                }
                override fun onConfigureFailed(active: CameraCaptureSession) { active.close(); fail() }
            }
            if (Build.VERSION.SDK_INT >= 28) {
                device.createCaptureSession(SessionConfiguration(SessionConfiguration.SESSION_REGULAR,
                    outputs.map(::OutputConfiguration), context.mainExecutor, callback))
            } else {
                @Suppress("DEPRECATION")
                device.createCaptureSession(outputs, callback, main)
            }
        } catch (_: CameraAccessException) {
            fail()
        } catch (_: RuntimeException) {
            fail()
        }
    }

    // TextureView 已处理传感器方向，补偿屏幕旋转并按短边居中裁剪。
    private fun transform(w: Int, h: Int) {
        val dims = size ?: return
        val rotation = (display?.rotation ?: Surface.ROTATION_0) * 90
        val swap = sensor % 180 != 0
        val bw = if (swap) dims.height else dims.width
        val bh = if (swap) dims.width else dims.height
        val scale = maxOf(w.toFloat() / bw, h.toFloat() / bh)
        setTransform(Matrix().apply {
            setScale(bw * scale / w, bh * scale / h, w / 2f, h / 2f)
            postRotate(-rotation.toFloat(), w / 2f, h / 2f)
        })
    }

    private fun fail() {
        if (closed) return
        close()
        unavailable()
    }

    fun close() {
        if (closed) return
        closed = true
        session?.close()
        camera?.close()
        preview?.release()
        val analysis = reader
        worker?.let { handler ->
            handler.post { analysis?.close() }
            handler.looper.quitSafely()
        }
        preview = null
        reader = null
        worker = null
        session = null
        camera = null
    }

    override fun onSurfaceTextureSizeChanged(t: SurfaceTexture, w: Int, h: Int) = transform(w, h)
    override fun onSurfaceTextureUpdated(t: SurfaceTexture) = Unit
    override fun onSurfaceTextureDestroyed(t: SurfaceTexture): Boolean {
        close()
        return true
    }
}
