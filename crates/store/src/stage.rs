//! How a processing stage looks from one Mac: the simplified lease (holder +
//! heartbeat) of `job.json`.

use chrono::{DateTime, TimeDelta, Utc};

use crate::device::DeviceInfo;
use crate::model::{Stage, StageState};

/// A stage held by another Mac whose heartbeat is older than this is shown as
/// interrupted (and never executed automatically).
pub const HEARTBEAT_STALE: TimeDelta = TimeDelta::minutes(5);

/// How a stage looks from this Mac.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageView {
    /// 未开始.
    Idle,
    /// Waiting to run. `here`: this Mac holds it.
    Queued {
        here: bool,
        device_name: String,
    },
    /// 进行中. `here`: on this Mac; otherwise "正在 <device_name> 上进行".
    Running {
        here: bool,
        device_name: String,
    },
    /// Held by another Mac whose heartbeat stopped >5 minutes ago:
    /// "已中断（<device_name>）". Only a manual rerun restarts it.
    Interrupted {
        device_name: String,
    },
    Done,
    /// 失败, with the readable error.
    Failed(String),
}

impl StageView {
    /// Queued or running (here or on a live Mac): can't be started again.
    pub fn is_active(&self) -> bool {
        matches!(self, StageView::Queued { .. } | StageView::Running { .. })
    }

    /// Short Chinese status for the UI.
    pub fn label(&self) -> String {
        match self {
            StageView::Idle => "未开始".into(),
            StageView::Queued { here: true, .. } => "排队中".into(),
            StageView::Running { here: true, .. } => "进行中".into(),
            StageView::Queued { device_name, .. } | StageView::Running { device_name, .. } => {
                format!("正在 {device_name} 上进行")
            }
            StageView::Interrupted { device_name } => format!("已中断（{device_name}）"),
            StageView::Done => "成功".into(),
            StageView::Failed(_) => "失败".into(),
        }
    }
}

/// Classifies `stage` for this Mac (`me`) at `now`. A stage this Mac holds is
/// always "here", however old its heartbeat: the scheduler resumes it.
pub fn stage_view(stage: &Stage, me: &DeviceInfo, now: DateTime<Utc>) -> StageView {
    match stage.state {
        StageState::Idle => return StageView::Idle,
        StageState::Done => return StageView::Done,
        StageState::Failed => return StageView::Failed(stage.error.clone()),
        StageState::Queued | StageState::Running => {}
    }
    let Some(holder) = &stage.holder else {
        return StageView::Interrupted {
            device_name: "未知设备".into(),
        };
    };
    let device_name = if holder.device_name.trim().is_empty() {
        "另一台 Mac".to_string()
    } else {
        holder.device_name.clone()
    };
    let here = holder.device_id == me.id;
    let fresh = stage
        .heartbeat_at
        .is_some_and(|hb| now - hb <= HEARTBEAT_STALE);
    if !here && !fresh {
        return StageView::Interrupted { device_name };
    }
    if stage.state == StageState::Queued {
        StageView::Queued { here, device_name }
    } else {
        StageView::Running { here, device_name }
    }
}
