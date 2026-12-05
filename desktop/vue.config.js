module.exports = {
    transpileDependencies: ['n-link-core'],
    chainWebpack: config => {
        config.plugin('html').tap(args => {
            args[0].title = 'SP-Link';
            return args;
        });
    },
}
