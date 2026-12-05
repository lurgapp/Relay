package dev.relay.mesh

import android.app.Application
import dev.relay.mesh.data.RelayRepository
import dev.relay.mesh.service.MessageNotifications
import dev.relay.mesh.transport.TransportCoordinator
import dev.relay.mesh.update.UpdateNotifications
import dev.relay.mesh.update.UpdateWorker

class RelayApplication : Application() {
    lateinit var repository: RelayRepository
        private set
    lateinit var coordinator: TransportCoordinator
        private set

    override fun onCreate() {
        super.onCreate()
        repository = RelayRepository(this)
        coordinator = TransportCoordinator(this, repository)
        RelayRuntime.attach(repository, coordinator)
        MessageNotifications.ensureChannel(this)
        UpdateNotifications.ensureChannel(this)
        if (UpdateNotifications.enabled(this)) {
            UpdateWorker.schedule(this)
        } else {
            UpdateWorker.cancel(this)
        }
    }
}

/** Process-wide composition root. The service and every screen see the same core. */
object RelayRuntime {
    lateinit var repository: RelayRepository
        private set
    lateinit var coordinator: TransportCoordinator
        private set

    fun attach(repository: RelayRepository, coordinator: TransportCoordinator) {
        this.repository = repository
        this.coordinator = coordinator
    }
}
