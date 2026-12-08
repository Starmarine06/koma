package tachiyomi.core.common.util.system

import logcat.LogPriority

@Suppress("UNUSED_PARAMETER")
fun logcat(priority: LogPriority = LogPriority.DEBUG, throwable: Throwable? = null, message: () -> String) {
    System.err.println("[koma-host] " + message())
}
