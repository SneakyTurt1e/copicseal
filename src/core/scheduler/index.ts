import { createExportTask, disposeExportTask, getExportTaskState } from '@/platform';

export interface ExportScheduleResult {
  taskId: string;
  /** 真正跑完的条目数（被取消时小于 items.length） */
  completed: number;
  cancelled: boolean;
}

export async function runScheduledExports<T>({
  items,
  runner,
  onProgress,
}: {
  items: T[];
  runner: (item: T, index: number) => Promise<void>;
  onProgress?: (completed: number, total: number) => void;
}): Promise<ExportScheduleResult> {
  const taskId = createExportTask(items.length);
  let completed = 0;
  let cancelled = false;

  try {
    for (let index = 0; index < items.length; index += 1) {
      if (getExportTaskState(taskId)?.cancelled) {
        cancelled = true;
        break;
      }

      await runner(items[index], index);
      completed = index + 1;
      onProgress?.(index + 1, items.length);
    }

    return { taskId, completed, cancelled };
  } finally {
    disposeExportTask(taskId);
  }
}
