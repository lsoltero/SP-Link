import {invoke} from '@tauri-apps/api/tauri';
import {listen} from '@tauri-apps/api/event';
import {open as openDialog} from '@tauri-apps/api/dialog';
import {Component, Vue} from 'vue-property-decorator';
import type {FileDropHandlers, GenericDevices} from 'n-link-core/components/devices';


export type DevId = { address: number; busNumber: number };

function devToString(dev: DevId) {
    return `${dev.busNumber}:${dev.address}`;
}

function stringToDev(dev: string): DevId {
    const parts = dev.split(':');
    // eslint-disable-next-line
    return {busNumber: Number.parseInt(parts[0]), address: Number.parseInt(parts[1])};
}

export type Version = { major: number; minor: number; patch: number; build: number };
export type Lcd = { width: number; height: number; bpp: number; sample_mode: number };
export type HardwareType =
    | "Cas"
    | "NonCas"
    | "CasCx"
    | "NonCasCx"
    | { Unknown: number };
// The current state of the calculator.
export type RunLevel =
    | "Recovery"
    | "Os"
    | { Unknown: number };
export type Battery =
    | "Powered"
    | "Low"
    | "Ok"
    | { Unknown: number };
export type Info = { free_storage: number; total_storage: number; free_ram: number; total_ram: number; version: Version; boot1_version: Version; boot2_version: Version; hw_type: HardwareType; clock_speed: number; lcd: Lcd; os_extension: string; file_extension: string; name: string; id: string; run_level: RunLevel; battery: Battery; is_charging: boolean };

export type FileInfo = { path: string; isDir: boolean; date: number; size: number };

export type Progress = { remaining: number; total: number };

export type PartialCmd = { action: 'download'; path: [string, number]; dest: string; replace: boolean }
    | { action: 'upload'; path: string; src: string }
    | { action: 'uploadOs'; src: string }
    | { action: 'deleteFile'; path: string }
    | { action: 'deleteDir'; path: string }
    | { action: 'createDir'; path: string }
    | { action: 'move'; src: string; dest: string }
    | { action: 'copy'; src: string; dest: string };

export type Cmd = { id: number } & PartialCmd;

// A TI-89 Titanium (src-tauri/src/ti89): what it says about itself, and its folders and
// variables (typ 0x1F is a folder).
export type Ti89Info = { name: string; osVersion: string; bootVersion: string; hwVersion: number; id: string; ramTotal: number; ramFree: number; flashTotal: number; flashFree: number; batteryOk: boolean;
    // On the SilverLink cable (src-tauri/src/ti89/dbus.rs): which model is tried, and whether its OS runs StarPilot-89.
    cable?: boolean; tested?: boolean; amsOk?: boolean; family?: string };
// A TI-89 transfer's progress: what it is, bytes done of total (0 while it isn't known), and what it is doing.
export type Ti89Progress = { title: string; done: number; total: number; name: string };
export type Ti89Entry = { folder: string; name: string; typ: number; size: number; archived: boolean; locked: boolean };

export type Device = { name: string; isCxIi: boolean; isTi89?: boolean; isCable?: boolean; ti89Info?: Ti89Info; ti89Progress?: Ti89Progress; needsDrivers: boolean; info?: Info; progress?: Progress; queue?: Cmd[]; running?: boolean; listVersion?: number; error?: string; restarting?: boolean };

async function downloadFile(dev: DevId | string, path: [string, number], dest: string, replace: boolean) {
    if (typeof dev === 'string') dev = stringToDev(dev);
    await invoke('download_file', {...dev, path, dest, replace});
}

async function uploadFile(dev: DevId | string, path: string, src: string) {
    if (typeof dev === 'string') dev = stringToDev(dev);
    await invoke('upload_file', {...dev, path, src});
}

async function uploadOs(dev: DevId | string, src: string) {
    if (typeof dev === 'string') dev = stringToDev(dev);
    await invoke('upload_os', {...dev, src});
}

async function deleteFile(dev: DevId | string, path: string) {
    if (typeof dev === 'string') dev = stringToDev(dev);
    await invoke('delete_file', {...dev, path});
}

async function deleteDir(dev: DevId | string, path: string) {
    if (typeof dev === 'string') dev = stringToDev(dev);
    await invoke('delete_dir', {...dev, path});
}

async function createDir(dev: DevId | string, path: string) {
    if (typeof dev === 'string') dev = stringToDev(dev);
    await invoke('create_nspire_dir', {...dev, path});
}

async function move(dev: DevId | string, src: string, dest: string) {
    if (typeof dev === 'string') dev = stringToDev(dev);
    await invoke('move_file', {...dev, src, dest});
}

async function copy(dev: DevId | string, src: string, dest: string) {
    if (typeof dev === 'string') dev = stringToDev(dev);
    await invoke('copy', {...dev, src, dest});
}

async function listDir(dev: DevId | string, path: string) {
    if (typeof dev === 'string') dev = stringToDev(dev);
    return await invoke('list_dir', {...dev, path}) as FileInfo[];
}

async function listAll(dev: DevId | string, path: FileInfo): Promise<FileInfo[]> {
    if (!path.isDir) return [path];
    try {
        const contents = await listDir(dev, path.path);
        const parts: FileInfo[] = [];
        for (const file of contents) {
            parts.push(...(await listAll(dev, {...file, path: `${path.path}/${file.path}`})));
        }
        parts.push(path);
        return parts;
    } catch (e) {
        console.error(path, e);
        return [];
    }
}

// Files a download would replace on this computer: shown by ReplaceFiles.vue, whose answer goes
// to `reply`. `others` is how many of the download's files are not among them.
export type ReplaceQuestion = { dir: string; names: string[]; others: number; reply: (replace: boolean) => void };

let queueId = 0;

@Component
class Devices extends Vue implements GenericDevices {
    devices: Record<string, Device> = {};
    enumerating = false;
    hasEnumerated = false;
    replaceQuestion: ReplaceQuestion | null = null;

    created() {
        this.enumerate().then(() => this.hasEnumerated = true, console.error);
        listen('addDevice', dev => {
            const payload = dev.payload as Device & DevId;
            const str = devToString(payload);
            const existing = this.devices[str] || {};
            this.$set(this.devices, str, {...existing, ...payload});
        });
        listen('removeDevice', dev => {
            this.$delete(this.devices, devToString(dev.payload as DevId));
        });
        // The calculator stopped answering: show it, and drop the operations still waiting
        // (each would only time out too). The one running ends when the calculator answers
        // or is unplugged.
        listen('deviceError', dev => {
            const payload = dev.payload as { message: string } & DevId;
            const device = this.devices[devToString(payload)];
            if (!device || device.restarting) return;
            this.$set(device, 'error', payload.message);
            if (device.queue) device.queue.splice(1);
        });
        listen('progress', dev => {
            const payload = dev.payload as Progress & DevId;
            const str = devToString(payload);
            this.$set(this.devices[str], 'progress', payload);
        });
        // A TI-89 transfer (src-tauri/src/ti89): shown by Ti89Files, which clears it when done.
        listen('ti89Progress', e => {
            const payload = e.payload as Ti89Progress & DevId;
            const device = this.devices[devToString(payload)];
            if (device) this.$set(device, 'ti89Progress', {title: payload.title, done: payload.done, total: payload.total, name: payload.name});
        });
    }

    async runQueue(dev: DevId | string) {
        if (typeof dev !== 'string') dev = devToString(dev);
        const device = this.devices[dev];
        if (!device?.queue || device.running) return;
        this.$set(device, 'running', true);
        // eslint-disable-next-line no-constant-condition
        while (true) {
            // The device has been removed
            if (!this.devices[dev]) return;

            const cmd = device.queue[0];
            if (!cmd) {
                device.running = false;
                // The queue is done: re-list the folder shown, once for the whole batch. Not while
                // the calculator restarts after an OS install: it comes back as a new device.
                if (!device.restarting) this.$set(device, 'listVersion', (device.listVersion || 0) + 1);
                return;
            }
            let ok = false;
            try {
                if (cmd.action === 'download') {
                    await downloadFile(dev, cmd.path, cmd.dest, cmd.replace);
                } else if (cmd.action === 'upload') {
                    await uploadFile(dev, cmd.path, cmd.src);
                } else if (cmd.action === 'uploadOs') {
                    await uploadOs(dev, cmd.src);
                } else if (cmd.action === 'deleteFile') {
                    await deleteFile(dev, cmd.path);
                } else if (cmd.action === 'deleteDir') {
                    await deleteDir(dev, cmd.path);
                } else if (cmd.action === 'createDir') {
                    await createDir(dev, cmd.path);
                } else if (cmd.action === 'move') {
                    await move(dev, cmd.src, cmd.dest);
                } else if (cmd.action === 'copy') {
                    await copy(dev, cmd.src, cmd.dest);
                }
                ok = true;
            } catch (e) {
                console.error(e);
            }
            if ('progress' in device) this.$delete(device, 'progress');
            device.queue.shift();
            // After an OS install the calculator restarts: it can't answer, and it comes back as
            // a new device. Asking it for its info now would only report it as not responding.
            if (cmd.action === 'uploadOs' && ok) {
                this.$set(device, 'restarting', true);
                if (device.error) this.$delete(device, 'error');
                continue;
            }
            try {
                await this.update(dev);
            } catch (e) {
                console.error(e);
            }
        }
    }

    private addToQueue(dev: string, ...cmds: PartialCmd[]) {
        const device = this.devices[dev];
        if (!device) return;
        if (!device.queue) {
            this.$set(device, 'queue', []);
        }
        device.queue?.push(...cmds.map(cmd => ({...cmd, id: queueId++} as Cmd)));
        this.runQueue(dev);
    }

    async enumerate() {
        this.enumerating = true;
        try {
            for (const dev of await invoke('enumerate') as (Device & DevId)[]) {
                this.$set(this.devices, devToString(dev as DevId), dev);
            }
        } finally {
            this.enumerating = false;
        }
    }

    async rescan() {
        await this.enumerate();
    }

    // Windows: give a calculator Microsoft's WinUSB driver (src-tauri/src/driver.rs), or switch
    // it back so that TI's driver is used again. The calculator then comes back with the other driver,
    // so look for it again for up to 20 s. Resolves to whether a calculator came back that
    // SP-Link can use (install) or that it no longer can (restore).
    async installDriver(dev: DevId | string): Promise<boolean> {
        if (typeof dev === 'string') dev = stringToDev(dev);
        await invoke('install_driver', {...dev});
        return await this.awaitDriverChange(false);
    }

    async restoreTiDriver(dev: DevId | string): Promise<boolean> {
        if (typeof dev === 'string') dev = stringToDev(dev);
        await this.close(dev).catch(console.error);
        await invoke('restore_ti_driver', {...dev});
        return await this.awaitDriverChange(true);
    }

    private async awaitDriverChange(needsDrivers: boolean): Promise<boolean> {
        for (let i = 0; i < 20; i++) {
            await new Promise(resolve => setTimeout(resolve, 1000));
            await this.enumerate().catch(console.error);
            if (Object.values(this.devices).some(d => d.needsDrivers === needsDrivers)) return true;
        }
        return false;
    }

    async open(dev: DevId | string) {
        if (typeof dev === 'string') dev = stringToDev(dev);
        if (this.devices[devToString(dev)]?.isTi89) {
            const ti89Info = await invoke('ti89_open', {...dev}) as Ti89Info;
            this.ti89Answered(devToString(dev), ti89Info);
            return;
        }
        const info = await invoke('open_device', {...dev});
        const device = this.devices[devToString(dev)];
        this.$set(device, 'info', info);
        // It answered: a "not responding" from an earlier try no longer holds.
        if (device.error) this.$delete(device, 'error');
    }

    // A TI-89 answered with its info: show it, and an earlier "doesn't answer" is over.
    ti89Answered(dev: string, info: Ti89Info) {
        const device = this.devices[dev];
        if (!device) return;
        this.$set(device, 'ti89Info', info);
        // The cable is listed by the calculator on it, which may be another one now.
        if (info.cable) this.$set(device, 'name', `${info.name} (SilverLink)`);
        if (device.error) this.$delete(device, 'error');
    }

    async close(dev: DevId | string) {
        if (typeof dev === 'string') dev = stringToDev(dev);
        await invoke('close_device', {...dev});
        this.$delete(this.devices[devToString(dev)], 'info');
        this.$delete(this.devices[devToString(dev)], 'ti89Info');
    }

    async update(dev: DevId | string) {
        if (typeof dev === 'string') dev = stringToDev(dev);
        const info = await invoke('update_device', {...dev});
        const device = this.devices[devToString(dev)];
        this.$set(device, 'info', info);
        // It answered, so any "not responding" error is over.
        if (device.error) this.$delete(device, 'error');
    }

    async listDir(dev: DevId | string, path: string) {
        return await listDir(dev, path);
    }

    async promptUploadFiles(dev: DevId | string, path: string) {
        if (typeof dev !== 'string') dev = devToString(dev);
        const files = await openDialog({filters:[{extensions:['tns'], name:'TNS files'}], multiple: true});
        for (const src of files) {
            this.addToQueue(dev, {action: 'upload', path, src});
        }
    }

    // Tauri turns files dropped onto the window into these events (fileDropEnabled is on by
    // default); the page gets no HTML drop events for them.
    async listenFileDrop(handlers: FileDropHandlers) {
        const stops = await Promise.all([
            listen('tauri://file-drop-hover', e => handlers.hover(e.payload as string[])),
            listen('tauri://file-drop', e => handlers.drop(e.payload as string[])),
            listen('tauri://file-drop-cancelled', () => handlers.cancel()),
        ]);
        return () => stops.forEach(stop => stop());
    }

    async uploadPaths(dev: DevId | string, path: string, srcs: string[]) {
        if (typeof dev !== 'string') dev = devToString(dev);
        const plan = await invoke('plan_drop', {paths: srcs}) as
            { uploads: { src: string; folder: string | null }[]; skipped: string[] };
        const folders = [...new Set(plan.uploads.map(u => u.folder).filter((f): f is string => !!f))];
        // If the folder already exists, creating it fails harmlessly and the files still go in.
        for (const folder of folders) {
            this.addToQueue(dev, {action: 'createDir', path: `${path}/${folder}`});
        }
        for (const {src, folder} of plan.uploads) {
            this.addToQueue(dev, {action: 'upload', path: folder ? `${path}/${folder}` : path, src});
        }
        return {skipped: plan.skipped};
    }

    async uploadOs(dev: DevId | string, filter: string) {
        if (typeof dev !== 'string') dev = devToString(dev);
        const src = await openDialog({filters:[{extensions:[filter], name:'TI Nspire OS upgrade files'}]}) as string | null;
        if (!src) return;
        this.addToQueue(dev, {action: 'uploadOs', src});
    }

    async uploadOsPath(dev: DevId | string, src: string) {
        if (typeof dev !== 'string') dev = devToString(dev);
        this.addToQueue(dev, {action: 'uploadOs', src});
    }

    async downloadFiles(dev: DevId | string, files: [string, number][]) {
        if (typeof dev !== 'string') dev = devToString(dev);
        const dest = await openDialog({directory: true}) as string | null;
        if (!dest) return;
        const answers = await this.askReplace(dest, files.map(([path]) => path.split('/').pop() as string));
        files.forEach((path, i) => {
            if (answers[i] === 'skip') return;
            this.addToQueue(dev as string, {action: 'download', path, dest, replace: answers[i] === 'replace'});
        });
    }

    // Before a download saves files called `names` in the folder `dir`: if some are there already,
    // ask once whether to replace them. What to do with each: 'new' has nothing in its way. The
    // backend (src-tauri/src/save.rs) replaces a file only where this says 'replace'.
    async askReplace(dir: string, names: string[]): Promise<('new' | 'replace' | 'skip')[]> {
        const exists = await invoke('files_exist', {dir, names}) as boolean[];
        const there = names.filter((_, i) => exists[i]);
        if (!there.length) return names.map(() => 'new');
        const replace = await new Promise<boolean>(reply => {
            this.replaceQuestion = {dir, names: there, others: names.length - there.length, reply};
        });
        this.replaceQuestion = null;
        return exists.map(e => !e ? 'new' : replace ? 'replace' : 'skip');
    }

    async delete(dev: DevId | string, files: FileInfo[]) {
        if (typeof dev !== 'string') dev = devToString(dev);
        const toDelete: FileInfo[] = [];
        for (const file of files) {
            toDelete.push(...await listAll(dev, file));
        }
        for (const file of toDelete) {
            this.addToQueue(dev, {action: file.isDir ? 'deleteDir' : 'deleteFile', path: file.path});
        }
    }

    async createDir(dev: DevId | string, path: string) {
        if (typeof dev !== 'string') dev = devToString(dev);
        this.addToQueue(dev, {action: 'createDir', path});
    }

    async copy(dev: DevId | string, src: string, dest: string) {
        if (typeof dev !== 'string') dev = devToString(dev);
        this.addToQueue(dev, {action: 'copy', src, dest});
    }

    async move(dev: DevId | string, src: string, dest: string) {
        if (typeof dev !== 'string') dev = devToString(dev);
        this.addToQueue(dev, {action: 'move', src, dest});
    }

    uploadFiles(): Promise<void> {
        return Promise.resolve(undefined);
    }

    uploadOsFile(): Promise<void> {
        return Promise.resolve(undefined);
    }
}


const devices = new Devices();
export default devices;
Vue.prototype.$devices = devices;
