use anlg_supervisor::dynamic::{DynamicSupervisor, DynamicSupervisorMsg, DynamicSupervisorOptions};
#[cfg(feature = "gguf")]
use anlg_supervisor::{
    RestartPolicy,
    dynamic::{ChildBackoffFn, DynChildSpec, DynSpawnFn, SupervisorError},
};
#[cfg(feature = "gguf")]
use ractor::registry;
use ractor::{ActorCell, ActorProcessingErr, ActorRef, concurrency::Duration};

use super::ServerType;
#[cfg(feature = "gguf")]
use super::internal::{InternalSTTActor, InternalSTTArgs};

pub type SupervisorRef = ActorRef<DynamicSupervisorMsg>;

pub const SUPERVISOR_NAME: &str = "stt_supervisor";

fn make_supervisor_options() -> DynamicSupervisorOptions {
    DynamicSupervisorOptions {
        max_children: Some(ServerType::ALL.len()),
        max_restarts: 100,
        max_window: Duration::from_secs(60 * 3),
        reset_after: Some(Duration::from_secs(30)),
    }
}

pub async fn spawn_stt_supervisor(
    parent: Option<ActorCell>,
) -> Result<(ActorRef<DynamicSupervisorMsg>, tokio::task::JoinHandle<()>), ActorProcessingErr> {
    let options = make_supervisor_options();

    let (supervisor_ref, handle) =
        DynamicSupervisor::spawn(SUPERVISOR_NAME.to_string(), options).await?;

    if let Some(parent_cell) = parent {
        supervisor_ref.get_cell().link(parent_cell);
    }

    Ok((supervisor_ref, handle))
}

#[cfg(feature = "gguf")]
pub async fn start_internal_stt(
    supervisor: &ActorRef<DynamicSupervisorMsg>,
    server_type: ServerType,
    args: InternalSTTArgs,
) -> Result<(), ActorProcessingErr> {
    let child_spec = create_internal_child_spec_with_args(server_type, args);
    DynamicSupervisor::spawn_child(supervisor.clone(), child_spec).await
}

#[cfg(feature = "gguf")]
fn create_internal_child_spec_with_args(
    server_type: ServerType,
    args: InternalSTTArgs,
) -> DynChildSpec {
    let spawn_fn = DynSpawnFn::new(move |supervisor: ActorCell, child_id: String| {
        let args = args.clone();
        async move {
            let (actor_ref, _handle) =
                DynamicSupervisor::spawn_linked(child_id, InternalSTTActor, args, supervisor)
                    .await?;
            Ok(actor_ref.get_cell())
        }
    });

    DynChildSpec {
        id: server_type.actor_name().to_string(),
        spawn_fn,
        restart: RestartPolicy::Transient,
        backoff_fn: Some(ChildBackoffFn::new(|_, _, _, _| {
            Some(Duration::from_millis(500))
        })),
        reset_after: None,
    }
}

pub async fn stop_stt_server(
    supervisor: &ActorRef<DynamicSupervisorMsg>,
    server_type: ServerType,
) -> Result<(), ActorProcessingErr> {
    #[cfg(feature = "gguf")]
    {
        let child_id = server_type.actor_name().to_string();
        let result = DynamicSupervisor::terminate_child(supervisor.clone(), child_id).await;
        if let Err(e) = result
            && !matches!(
                e.downcast_ref::<SupervisorError>(),
                Some(SupervisorError::ChildNotFound { .. })
            )
        {
            return Err(e);
        }
        wait_for_actor_shutdown(InternalSTTActor::name(server_type)).await;
    }
    #[cfg(not(feature = "gguf"))]
    let _ = (supervisor, server_type);

    Ok(())
}

pub async fn stop_all_stt_servers(
    supervisor: &ActorRef<DynamicSupervisorMsg>,
) -> Result<(), ActorProcessingErr> {
    for server_type in ServerType::ALL {
        let _ = stop_stt_server(supervisor, server_type).await;
    }
    Ok(())
}

#[cfg(feature = "gguf")]
async fn wait_for_actor_shutdown(actor_name: ractor::ActorName) {
    for _ in 0..50 {
        if registry::where_is(actor_name.clone()).is_none() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}
