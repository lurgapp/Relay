package dev.relay.mesh.util

import android.content.Context
import android.os.Build
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.view.HapticFeedbackConstants
import android.view.View

object Haptics {
    private fun vibrator(view: View): Vibrator? {
        val context = view.context
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            (context.getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as? VibratorManager)?.defaultVibrator
        } else {
            @Suppress("DEPRECATION")
            context.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
        }
    }

    private fun effect(view: View, effect: Int) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            runCatching { vibrator(view)?.vibrate(VibrationEffect.createPredefined(effect)) }
        }
    }

    fun tick(view: View) {
        view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
        effect(view, VibrationEffect.EFFECT_TICK)
    }

    fun click(view: View) {
        view.performHapticFeedback(HapticFeedbackConstants.CONTEXT_CLICK)
        effect(view, VibrationEffect.EFFECT_CLICK)
    }

    fun heavy(view: View) {
        view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        effect(view, VibrationEffect.EFFECT_HEAVY_CLICK)
    }

    fun confirm(view: View) {
        view.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
        effect(view, VibrationEffect.EFFECT_CLICK)
    }

    fun recordStart(view: View) {
        view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        effect(view, VibrationEffect.EFFECT_CLICK)
    }

    fun recordLock(view: View) {
        view.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
        effect(view, VibrationEffect.EFFECT_HEAVY_CLICK)
    }

    fun recordCancel(view: View) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            view.performHapticFeedback(HapticFeedbackConstants.REJECT)
        } else {
            view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
        }
        effect(view, VibrationEffect.EFFECT_TICK)
    }

    fun scrubTick(view: View) {
        view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
        effect(view, VibrationEffect.EFFECT_TICK)
    }
}
