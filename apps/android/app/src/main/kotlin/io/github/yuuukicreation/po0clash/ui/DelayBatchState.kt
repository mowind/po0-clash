package io.github.yuuukicreation.po0clash.ui

import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update

// Ownership checks and busy updates share one lock so a replaced batch cannot clear its replacement's markers.
internal class DelayBatchState(private val busy: MutableStateFlow<Set<String>>) {
    private val lock = Any()
    private var owner: Job? = null
    private var owned: Set<String> = emptySet()

    fun begin(owner: Job, keys: Set<String>): Job? = synchronized(lock) {
        val previous = this.owner
        busy.update { (it - owned) + keys }
        this.owner = owner
        owned = keys
        previous
    }

    fun isBlocked(keys: Set<String>): Boolean = synchronized(lock) {
        keys.any { it in busy.value && it !in owned }
    }

    fun apply(owner: Job, done: Set<String>, apply: () -> Boolean): Boolean = synchronized(lock) {
        if (this.owner !== owner) return false
        if (!apply()) return false
        if (done.isNotEmpty()) {
            owned = owned - done
            busy.update { it - done }
        }
        true
    }

    fun finish(owner: Job) = synchronized(lock) {
        if (this.owner !== owner) return
        busy.update { it - owned }
        this.owner = null
        owned = emptySet()
    }
}
