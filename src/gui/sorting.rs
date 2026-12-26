//! Ordenações grandes. Uma tarefa por lista, mesmo após vários cliques.
//! A seta, as ações e a seleção seguem os itens que a pessoa ainda vê.
use std::sync::Arc;

use kit_rune::rune::Waker;

use super::background::Request;
use crate::app::controller::ExplorerController;
use crate::core::models::{ExplorerItem, SortColumn};

pub(super) type Order = (SortColumn, bool);
type Build<T> = fn(&[ExplorerItem], &[usize], Order, Order) -> T;

pub(super) struct Sorting<T> {
    version: u64,
    source: Arc<Vec<usize>>,
    running: Order,
    requested: Order,
    build: Build<T>,
    job: Request<T>,
}

impl<T: Send + 'static> Sorting<T> {
    pub(super) fn click(
        slot: &mut Option<Self>,
        ctrl: &ExplorerController,
        waker: &Waker,
        current: Order,
        column: SortColumn,
        build: Build<T>,
    ) {
        if let Some(sort) = slot
            && sort.version == ctrl.state.load_version
            && sort.same_list(ctrl)
        {
            sort.requested = column.after(sort.requested);
        } else {
            *slot = Some(Self::start(ctrl, waker, column.after(current), build));
        }
    }

    fn start(ctrl: &ExplorerController, waker: &Waker, order: Order, build: Build<T>) -> Self {
        let items = Arc::clone(&ctrl.state.all_items);
        let visible = Arc::clone(&ctrl.state.visible);
        let list_order = ctrl.sort_order();
        Self {
            version: ctrl.state.load_version,
            source: Arc::clone(&visible),
            running: order,
            requested: order,
            build,
            job: Request::start(waker, move || {
                Ok(build(&items, &visible, list_order, order))
            }),
        }
    }

    /// Um filtro local pode trocar as linhas sem recarregar a pasta.
    pub(super) fn same_list(&self, ctrl: &ExplorerController) -> bool {
        Arc::ptr_eq(&self.source, &ctrl.state.visible)
    }

    /// Se a pessoa mudou de ideia, só a última ordem pedida importa.
    pub(super) fn poll(
        slot: &mut Option<Self>,
        ctrl: &ExplorerController,
        waker: &Waker,
        current: Order,
    ) -> Option<Result<(Order, T), String>> {
        let sort = slot.as_mut()?;
        if sort.version != ctrl.state.load_version {
            *slot = None;
            return None;
        }
        let result = sort.job.take_result()?;
        let order = sort.requested;
        if order == current {
            *slot = None;
            return None;
        }
        if order != sort.running {
            *sort = Self::start(ctrl, waker, order, sort.build);
            return None;
        }
        *slot = None;
        Some(result.map(|items| (order, items)))
    }
}
