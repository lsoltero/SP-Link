module.exports = {
    transpileDependencies: ['n-link-core'],
    // Compile TypeScript in one process. With worker threads (the default on a many-core
    // machine) some components were compiled without the project's TypeScript settings
    // (no esModuleInterop), so `import fileSize from 'filesize'` came out undefined and the
    // component failed to draw.
    parallel: false,
    chainWebpack: config => {
        config.plugin('html').tap(args => {
            args[0].title = 'SP-Link';
            return args;
        });
    },
}
