package tachiyomi.core.common.util.lang

import kotlinx.coroutines.suspendCancellableCoroutine
import rx.Observable
import rx.Subscriber
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

suspend fun <T> Observable<T>.awaitSingle(): T = suspendCancellableCoroutine { cont ->
    val sub = single().subscribe(
        { cont.resume(it) },
        { cont.resumeWithException(it) },
    )
    cont.invokeOnCancellation { sub.unsubscribe() }
}
