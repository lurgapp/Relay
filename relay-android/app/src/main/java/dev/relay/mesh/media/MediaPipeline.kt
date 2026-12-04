package dev.relay.mesh.media

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.graphics.Matrix
import android.net.Uri
import android.os.Build
import android.media.ExifInterface
import java.io.File
import java.io.FileOutputStream
import java.util.UUID

object MediaPipeline {
    /** Downscale to at most 960 px on the long edge and encode a WebP. */
    fun compressImage(context: Context, uri: Uri, maxDimension: Int = 960, quality: Int = 78): File {
        val bitmap = decode(context, uri)
        val scaled = scale(bitmap, maxDimension)
        if (scaled !== bitmap) bitmap.recycle()
        val target = File(context.cacheDir, "relay_img_${UUID.randomUUID()}.webp")
        val format = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Bitmap.CompressFormat.WEBP_LOSSY
        } else {
            @Suppress("DEPRECATION")
            Bitmap.CompressFormat.WEBP
        }
        FileOutputStream(target).use { output ->
            if (!scaled.compress(format, quality, output)) {
                throw IllegalStateException("WebP encoder rejected the image")
            }
        }
        scaled.recycle()
        return target
    }

    fun copyToCache(context: Context, uri: Uri, preferredName: String? = null): File {
        val name = preferredName?.takeIf { it.isNotBlank() } ?: "file_${UUID.randomUUID()}"
        val safe = name.replace(Regex("[^A-Za-z0-9._ -]"), "_").take(80)
        val target = File(context.cacheDir, "relay_file_${UUID.randomUUID()}_$safe")
        context.contentResolver.openInputStream(uri)?.use { input ->
            target.outputStream().use { output -> input.copyTo(output) }
        } ?: throw IllegalStateException("Cannot open selected file")
        return target
    }

    private fun decode(context: Context, uri: Uri): Bitmap {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val source = ImageDecoder.createSource(context.contentResolver, uri)
            ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                val longest = maxOf(info.size.width, info.size.height)
                if (longest > 2048) {
                    val ratio = 2048f / longest
                    decoder.setTargetSize(
                        (info.size.width * ratio).toInt().coerceAtLeast(1),
                        (info.size.height * ratio).toInt().coerceAtLeast(1),
                    )
                }
            }
        } else {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            context.contentResolver.openInputStream(uri)?.use {
                BitmapFactory.decodeStream(it, null, bounds)
            }
            var sample = 1
            while (maxOf(bounds.outWidth, bounds.outHeight) / sample > 2048) sample *= 2
            val options = BitmapFactory.Options().apply { inSampleSize = sample }
            val bitmap = context.contentResolver.openInputStream(uri)?.use {
                BitmapFactory.decodeStream(it, null, options)
            } ?: throw IllegalStateException("Cannot decode image")
            val rotation = context.contentResolver.openInputStream(uri)?.use { stream ->
                ExifInterface(stream).getAttributeInt(
                    ExifInterface.TAG_ORIENTATION,
                    ExifInterface.ORIENTATION_NORMAL,
                )
            } ?: ExifInterface.ORIENTATION_NORMAL
            when (rotation) {
                ExifInterface.ORIENTATION_ROTATE_90 -> bitmap.rotate(90f)
                ExifInterface.ORIENTATION_ROTATE_180 -> bitmap.rotate(180f)
                ExifInterface.ORIENTATION_ROTATE_270 -> bitmap.rotate(270f)
                else -> bitmap
            }
        }
    }

    private fun Bitmap.rotate(degrees: Float): Bitmap {
        val matrix = Matrix().apply { postRotate(degrees) }
        val result = Bitmap.createBitmap(this, 0, 0, width, height, matrix, true)
        if (result !== this) recycle()
        return result
    }

    private fun scale(bitmap: Bitmap, maxDimension: Int): Bitmap {
        val longest = maxOf(bitmap.width, bitmap.height)
        if (longest <= maxDimension) return bitmap
        val ratio = maxDimension.toFloat() / longest
        return Bitmap.createScaledBitmap(
            bitmap,
            (bitmap.width * ratio).toInt().coerceAtLeast(1),
            (bitmap.height * ratio).toInt().coerceAtLeast(1),
            true,
        )
    }
}
